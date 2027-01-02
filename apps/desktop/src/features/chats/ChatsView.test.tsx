import { readFileSync } from "node:fs";
import { join } from "node:path";
import { revealFailureDetails } from "@/test/failure-details";
// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import userEvent from "@testing-library/user-event";
import {
  ChatClientContext,
  ChatError,
  type ChatClient,
  type ChatSnapshot,
  type FolderFile,
  type HarnessSetting,
  type LinkedRecord,
  type LinkRef,
  type Step,
  type TranscriptItem,
  type WorktreeFolder,
} from "@/features/chats/client";
import { ChatContext } from "@/features/chats/ChatContext";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { notificationClient } from "@/lib/api/notifications";
import { resetNotificationPermission } from "@/lib/notification-permission";
import { setPreference } from "@/lib/preferences";
import { addQuote, clearQuotes, quoteDraft } from "@/features/chats/quotes";
import { ChatsView } from "@/features/chats/ChatsView";
import {
  handoverSituation,
  SITUATION_PARTIES,
} from "@/features/chats/handover/situations";
import * as transcript from "@/features/chats/Transcript";
import { setTranscriptDetail } from "@/features/chats/transcript-detail";
import { rememberHarness } from "@/features/chats/harness-selection";
import {
  createHostChatClient,
  preloadFullHostChatClient,
  type HostBridge,
} from "@/features/chats/host-client";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  PlanNavigation,
  ProjectNavigation,
} from "@/features/documents/navigation";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import {
  chatState,
  createMockChatClient,
  hostProblem,
  type MockChat,
} from "@/features/chats/mock-client";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
Element.prototype.scrollIntoView ??= () => {};
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.mocked(invoke).mockReset();
  vi.unstubAllGlobals();
  resetNotificationPermission();
  localStorage.clear();
});

const at = "2026-11-10T10:00:00Z";
const png =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGPY2BLxHwAGBAKNbLAvQQAAAABJRU5ErkJggg==";
const screenshotBytes = Uint8Array.from(atob(png), (byte) =>
  byte.charCodeAt(0),
);
const reply = (id: string, text: string): TranscriptItem => ({
  id,
  at,
  kind: "response",
  text,
  state: "complete",
});
const approval: TranscriptItem = {
  id: "req-1",
  at,
  kind: "request",
  request: "approval",
  title: "Codex wants to run",
  subject: "npm install @pagerduty/pdjs",
  options: [
    { id: "once", label: "Allow once", approval_scope: "allow_once" },
    {
      id: "session",
      label: "Allow for this session",
      approval_scope: "allow_for_session",
    },
    { id: "deny", label: "Deny", approval_scope: "deny_once" },
  ],
  free_text: false,
  state: "pending",
};

beforeAll(async () => {
  await preloadFullHostChatClient();
});

async function open(
  chats: MockChat[],
  title?: string,
  {
    openPlan = () => {},
    openProject = () => {},
    extraRecords = [],
    openSettings = null,
    signal = fakeChangeSignal(),
    wrapClient = (client) => client,
  }: {
    openPlan?: (id: string) => void;
    openProject?: (id: string) => void;
    extraRecords?: LinkedRecord[];
    openSettings?: React.ContextType<typeof SettingsNavigation>;
    signal?: ReturnType<typeof fakeChangeSignal>;
    wrapClient?: (client: ChatClient) => ChatClient;
  } = {},
) {
  const client = createMockChatClient({
    chats,
    records: [
      {
        kind: "ticket",
        id: "t14",
        reference: "T-14",
        title: "Show the remaining wait time",
        status: "Todo",
      },
      { kind: "document", id: "d1", title: "Login hardening spec" },
      { kind: "project", id: "p1", title: "Storefront" },
      ...extraRecords,
    ],
  });
  render(
    <TestReads signal={signal}>
      <SettingsNavigation.Provider value={openSettings}>
        <PlanNavigation.Provider value={openPlan}>
          <ProjectNavigation.Provider value={openProject}>
            <ChatClientContext value={wrapClient(client)}>
              <ChatProvider>
                <StatusLineRegion>
                  <ChatsView />
                </StatusLineRegion>
              </ChatProvider>
            </ChatClientContext>
          </ProjectNavigation.Provider>
        </PlanNavigation.Provider>
      </SettingsNavigation.Provider>
    </TestReads>,
  );
  const first = chats[0];
  if (first) {
    fireEvent.click(
      await screen.findByRole("button", {
        name: new RegExp(`^${title ?? first.chat.title}`),
      }),
    );
    await screen.findByRole("heading", { name: title ?? first.chat.title });
  }
  return client;
}
const one = (over: Parameters<typeof chatState>[0], items?: TranscriptItem[]) =>
  [{ chat: chatState(over), ...(items && { items }) }] satisfies MockChat[];
const composer = (name = "Message Codex") => screen.getByLabelText(name);
const type = (text: string, name?: string) =>
  fireEvent.change(composer(name), { target: { value: text } });
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const noButton = (name: string | RegExp) =>
  expect(screen.queryByRole("button", { name })).toBeNull();
const conversation = () =>
  within(document.querySelector<HTMLElement>(".chat-scroll")!);
/** The working line's words. */
const working = () => document.querySelector(".chat-working")?.textContent;
/** Cmd+Enter in the message box: steer the running turn. */
const steerNow = () =>
  fireEvent.keyDown(
    document.querySelector("textarea.chat-input, .chat-composer textarea")!,
    {
      key: "Enter",
      metaKey: true,
    },
  );
const openMenu = (name: string) =>
  fireEvent.keyDown(button(name), { key: "Enter" });

/** Report whether the transcript's beginning is within the browser's preload area. */
function observeEarlierHistory() {
  const observers = new Map<Element, IntersectionObserverCallback>();
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      private target?: Element;
      constructor(private callback: IntersectionObserverCallback) {}
      observe(target: Element) {
        if (!target.hasAttribute("data-chat-history-edge")) return;
        this.target = target;
        observers.set(target, this.callback);
      }
      disconnect() {
        if (this.target) observers.delete(this.target);
      }
    },
  );
  return (isIntersecting = true) => {
    const active = [...observers.values()];
    act(() => {
      for (const callback of active)
        callback(
          [{ isIntersecting } as IntersectionObserverEntry],
          {} as IntersectionObserver,
        );
    });
    return active.length;
  };
}

test("scrolling near the beginning loads successive pages of older replies", async () => {
  const approachTop = observeEarlierHistory();
  const client = await open(
    one({ id: "c1", title: "Long Chat" }, [
      reply("earliest", "An older reply"),
      {
        id: "recent-0",
        at,
        kind: "user",
        text: "Recent message 0",
        delivery: "delivered",
      },
      ...Array.from({ length: 399 }, (_, index) => ({
        id: `recent-step-${index}`,
        at,
        kind: "steps" as const,
        steps: [{ kind: "run" as const, target: "npm test" }],
        turn_id: "long-turn",
      })),
    ]),
  );
  const openChat = vi.spyOn(client, "openChat");
  await waitFor(() => expect(approachTop(false)).toBe(1));
  expect(openChat).not.toHaveBeenCalled();
  expect(conversation().queryByText("An older reply")).toBeNull();

  expect(approachTop()).toBe(1);
  expect(approachTop()).toBe(0);
  expect(await conversation().findByText("Recent message 0")).toBeTruthy();
  expect(conversation().queryByText("An older reply")).toBeNull();

  expect(approachTop()).toBe(1);
  expect(await conversation().findByText("An older reply")).toBeTruthy();
  expect(approachTop()).toBe(0);
  expect(openChat).not.toHaveBeenCalled();
  expect(conversation().getAllByText("Recent message 0")).toHaveLength(1);
});

test("an intersecting history edge waits for a delivered page's command to settle", async () => {
  const approachTop = observeEarlierHistory();
  const acknowledge = deferred<void>();
  const client = await open(
    one({ id: "c1", title: "Long Chat" }, [
      reply("first", "The very first reply"),
      ...Array.from({ length: 400 }, (_, index) =>
        reply(`reply-${index}`, `Reply number ${index}`),
      ),
    ]),
  );
  const load = client.loadEarlier;
  const earlier = vi
    .spyOn(client, "loadEarlier")
    .mockImplementationOnce(async (...args) => {
      await load(...args);
      await acknowledge.promise;
    });
  expect(approachTop()).toBe(1);
  await conversation().findByText("Reply number 0");
  // The edge is still in range. A new observer would fire and lose that
  // intersection while the command is still pending.
  expect(approachTop()).toBe(0);
  expect(earlier).toHaveBeenCalledOnce();
  await act(async () => acknowledge.resolve());
  expect(approachTop()).toBe(1);
  expect(await conversation().findByText("The very first reply")).toBeTruthy();
  expect(earlier).toHaveBeenCalledTimes(2);
});

test.each(["mock client", "desktop client"])(
  "a page that starts partway through a turn keeps the visible note in place (%s)",
  async (source) => {
    const approachTop = observeEarlierHistory();
    const note = (id: string, message: string): TranscriptItem => ({
      id,
      at,
      kind: "marker",
      reason: "note",
      message,
      turn_id: "long-turn",
    });
    const desktopOpen = vi.fn<HostBridge["invoke"]>();
    const deliverPage = deferred<void>();
    const client = await open(
      one({ id: "split-turn", title: "Long turn" }, [
        note("earlier", "Earlier part of the turn"),
        note("visible", "Visible note"),
        ...Array.from({ length: 199 }, (_, index) => ({
          id: `step-${index}`,
          at,
          kind: "steps" as const,
          steps: [{ kind: "run" as const, target: "npm test" }],
          turn_id: "long-turn",
        })),
      ]),
      undefined,
      {
        wrapClient: (mock) => {
          const mockPage = mock.loadEarlier;
          if (source === "mock client") {
            vi.spyOn(mock, "loadEarlier").mockImplementation(
              async (...args) => {
                await deliverPage.promise;
                await mockPage(...args);
              },
            );
            return mock;
          }
          const signal = new AbortController();
          let unsubscribe: (() => void) | undefined;
          desktopOpen.mockImplementation(async (command, args) => {
            if (command === "chat_close") {
              unsubscribe?.();
              return;
            }
            if (command === "chat_earlier") {
              await deliverPage.promise;
              return mockPage(
                String(args?.chatId),
                Number(args?.before),
                signal.signal,
              );
            }
            if (command !== "chat_open")
              throw new Error(`Unexpected ${command}`);
            const id = String(args?.chatId);
            const snapshot = await mock.openChat(id, signal.signal);
            const changes = args?.changes as Parameters<
              typeof mock.subscribe
            >[2];
            unsubscribe = mock.subscribe(
              id,
              snapshot.cursor,
              changes,
              signal.signal,
            );
            return { subscription: 1, snapshot };
          });
          const host = createHostChatClient({
            invoke: desktopOpen,
            listen: async () => () => {},
            channel: (feed) => feed,
            pickFolder: async () => null,
            saveFile: async () => null,
          });
          return {
            ...mock,
            openChat: host.openChat,
            loadEarlier: host.loadEarlier,
            subscribe: host.subscribe,
          };
        },
      },
    );
    const visible = await conversation().findByText("Visible note");
    const box = visible.closest<HTMLElement>(".chat-scroll")!;
    const rect = (top: number, height: number) =>
      new DOMRect(0, top, 600, height);
    Object.defineProperties(box, {
      clientHeight: { value: 200 },
      scrollHeight: { value: 1200 },
    });
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(
      function (this: HTMLElement) {
        if (this === box) return rect(0, 200);
        const earlierLoaded = box.textContent?.includes(
          "Earlier part of the turn",
        );
        const noteTop = earlierLoaded ? 156 : 56;
        if (
          this.matches(".chat-note") &&
          this.textContent?.includes("Visible note")
        )
          return rect(noteTop - box.scrollTop, 32);
        if (this.matches(".chat-turnpart"))
          return rect(56 - box.scrollTop, noteTop + 32 - 56);
        return rect(0, 0);
      },
    );

    box.scrollTop = 1000;
    fireEvent.wheel(box, { deltaY: -960 });
    box.scrollTop = 40;
    fireEvent.scroll(box);
    expect(visible.closest(".chat-note")!.getBoundingClientRect().top).toBe(16);

    expect(approachTop()).toBe(1);
    act(() => {
      for (let index = 0; index < 200; index++)
        client.push("split-turn", {
          id: `new-step-${index}`,
          at,
          kind: "steps",
          steps: [{ kind: "run", target: "npm test" }],
          turn_id: "long-turn",
        });
      client.push("split-turn", note("new-200", "Live update 200"));
    });
    expect(await conversation().findByText("Live update 200")).toBeTruthy();
    expect(conversation().queryByText("Earlier part of the turn")).toBeNull();
    await act(async () => deliverPage.resolve());
    await conversation().findByText("Earlier part of the turn");
    expect(conversation().getAllByText("Visible note")).toHaveLength(1);
    expect(conversation().getAllByText("Live update 200")).toHaveLength(1);
    const rebuilt = conversation()
      .getByText("Visible note")
      .closest(".chat-note")!;
    expect(rebuilt.getBoundingClientRect().top).toBe(16);
    if (source === "desktop client") {
      expect(desktopOpen).toHaveBeenCalledWith("chat_earlier", {
        chatId: "split-turn",
        before: 2,
        subscription: 1,
      });
      expect(
        desktopOpen.mock.calls.filter(([name]) => name === "chat_open"),
      ).toHaveLength(1);
    }
  },
);

test("a failed history load pauses automatic paging even if the feed reconnects", async () => {
  const approachTop = observeEarlierHistory();
  const message = (id: string, text: string): TranscriptItem => ({
    id,
    at,
    kind: "user",
    text,
    delivery: "delivered",
  });
  const client = await open(
    one({ id: "c1", title: "Long Chat" }, [
      reply("earliest", "An older reply"),
      ...Array.from({ length: 200 }, (_, index) =>
        message(`recent-${index}`, `Recent message ${index}`),
      ),
    ]),
  );
  const page = deferred<void>();
  const openChat = vi.spyOn(client, "openChat");
  const loadEarlier = vi
    .spyOn(client, "loadEarlier")
    .mockReturnValueOnce(page.promise);
  expect(approachTop()).toBe(1);
  const loadingSignal = loadEarlier.mock.calls[0]?.[2];

  act(() => client.push("c1", message("live", "An update while loading")));
  expect(conversation().getByText("An update while loading")).toBeTruthy();

  act(() => {
    client.dropChanges("c1", 1);
    client.push("c1", message("missed", "An update missed by the feed"));
    client.push("c1", message("next", "An update after the gap"));
  });
  expect(openChat).toHaveBeenCalledTimes(1);
  expect(
    await conversation().findByText("An update missed by the feed"),
  ).toBeTruthy();

  await act(async () => page.reject(new Error("History load failed")));
  expect(conversation().getByText("Recent message 0")).toBeTruthy();
  expect(loadingSignal?.aborted).toBe(true);
  expect(openChat.mock.calls[0]?.[1]).not.toBe(loadingSignal);

  expect(approachTop()).toBe(0);
  expect(openChat).toHaveBeenCalledTimes(1);
  fireEvent.click(button("Retry"));
  expect(await conversation().findByText("An older reply")).toBeTruthy();
  expect(document.activeElement).toBe(document.querySelector(".chat-scroll"));
});

test("an idle Chat sends what was typed and shows the turn as working, not done", async () => {
  await open(one({ id: "c1", title: "Limiter" }));
  // Send names its action even while there is nothing to send; no Stop yet.
  expect(button("Send")).toHaveProperty("disabled", true);
  noButton("Stop");
  type("Add a rate limiter");
  fireEvent.click(button("Send"));
  expect(await screen.findByText("Add a rate limiter")).toBeTruthy();
  // The turn's clock counts from the host's start time.
  expect(working()).toMatch(/^Working for \d/);
  // One polite status says the turn started.
  expect(document.querySelector(".chat-dock [aria-live]")?.textContent).toBe(
    "Working",
  );
  await waitFor(() =>
    expect(composer("Queue for Codex")).toHaveProperty("value", ""),
  );
  // A turn runs and the box is empty: named Stop takes Queue's place.
  expect(button("Stop").getAttribute("aria-keyshortcuts")).toBe("Escape");
  noButton("Queue");
  noButton("Send");
});

test("while a turn runs, Enter queues, Cmd+Enter steers, and the caret holds both", async () => {
  await open(
    one({
      id: "c1",
      title: "Limiter",
      activity: "working",
      steering: {
        available: true,
        effect: "Joins after the current tool finishes",
      },
    }),
  );
  type("also cover the admin login", "Queue for Codex");
  fireEvent.keyDown(composer("Queue for Codex"), { key: "Enter" });
  const queue = await screen.findByRole("list", { name: "Queued messages" });
  expect(within(queue).getByText("also cover the admin login")).toBeTruthy();
  expect(queueHead("Queued")).toBeTruthy();

  type("use Redis", "Queue for Codex");
  fireEvent.keyDown(composer("Queue for Codex"), {
    key: "Enter",
    metaKey: true,
  });
  expect(await screen.findByText("use Redis")).toBeTruthy();
  expect(within(queue).queryByText("use Redis")).toBeNull();

  // With nothing typed, Stop replaces Queue and there is no caret menu.
  noButton("More ways to send");
  noButton("Queue");
  type("and the reset link", "Queue for Codex");
  openMenu("More ways to send");
  const menu = await screen.findByRole("menu");
  expect(within(menu).getByText("Steer now")).toBeTruthy();
  expect(
    within(menu).getByText("Joins after the current tool finishes"),
  ).toBeTruthy();
  fireEvent.click(within(menu).getByRole("menuitem", { name: /Queue/ }));
  expect(await within(queue).findByText("and the reset link")).toBeTruthy();

  for (const remove of screen.getAllByRole("button", {
    name: "Remove from queue",
  }))
    fireEvent.click(remove);
  await waitFor(() =>
    expect(screen.queryByRole("list", { name: "Queued messages" })).toBeNull(),
  );
});

test("Cmd+Enter in an empty box steers the top queued message", async () => {
  await open(
    one({
      id: "c1",
      title: "Limiter",
      activity: "working",
      queue: [
        { id: "q1", text: "first queued", editing: false },
        { id: "q2", text: "second queued", editing: false },
      ],
      steering: {
        available: true,
        effect: "Joins after the current tool finishes",
      },
    }),
  );
  const queue = await screen.findByRole("list", { name: "Queued messages" });
  expect(within(queue).getByText("first queued")).toBeTruthy();
  fireEvent.keyDown(composer("Queue for Codex"), {
    key: "Enter",
    metaKey: true,
  });
  await waitFor(() =>
    expect(within(queue).queryByText("first queued")).toBeNull(),
  );
  expect(within(queue).getByText("second queued")).toBeTruthy();
});

test("a harness that cannot be steered reads Queue, with no caret", async () => {
  await open(
    one({
      id: "c1",
      title: "Limiter",
      activity: "working",
      steering: { available: false },
    }),
  );
  type("then update the docs", "Queue for Codex");
  noButton("Send");
  noButton("Steer");
  noButton("More ways to send");
  expect(button("Stop")).toBeTruthy();
  expect(button("Queue").getAttribute("aria-description")).toContain(
    "Codex can't steer, so this waits for the turn to end.",
  );
  fireEvent.click(button("Queue"));
  const queue = await screen.findByRole("list", { name: "Queued messages" });
  expect(within(queue).getByText("then update the docs")).toBeTruthy();
  // Steering cannot reach a turn that cannot be steered, by button or chord.
  noButton("Send now");
  noButton("Steer");
  fireEvent.keyDown(composer("Queue for Codex"), {
    key: "Enter",
    metaKey: true,
  });
  expect(screen.queryByRole("button", { name: "Steer" })).toBeNull();
});

test("a queue failure leaves the pending Chat history status visible", async () => {
  await open(
    one({
      id: "c1",
      title: "Limiter",
      activity: "working",
      saving_history: true,
      steering: { available: false },
    }),
    undefined,
    {
      wrapClient: (client) => {
        vi.spyOn(client, "queue").mockRejectedValueOnce(
          new ChatError("workspace_locked", "The Workspace is busy."),
        );
        return client;
      },
    },
  );

  type("then update the docs", "Queue for Codex");
  fireEvent.click(button("Queue"));

  expect(await screen.findByText("Couldn't queue the message.")).toBeTruthy();
  expect(
    await screen.findByText("Saving history", {}, { timeout: 3_000 }),
  ).toBeTruthy();
});

test("a storage failure and the uncertain delivery decision are both visible", async () => {
  await open(
    one({
      id: "c1",
      title: "Limiter",
      problem: { kind: "uncertain_delivery", message_id: "u1" },
      storage_problem: hostProblem(
        { kind: "failed", message: "Chat storage failed." },
        "Codex",
      ),
    }),
  );

  expect(screen.getByText(/^Chat storage failed\./)).toBeTruthy();
  expect(button("Check again")).toBeTruthy();
  expect(button("Send again")).toBeTruthy();
  expect(button("Don't send")).toBeTruthy();
});

test("a steer the harness refused is a queue card that says so and why", async () => {
  await open(
    one({
      id: "c1",
      title: "Limiter",
      activity: "working",
      queue: [
        {
          id: "q1",
          text: "also cover the admin login",
          refused_steer: "a tool is still running",
        },
      ],
    }),
  );
  const queue = await screen.findByRole("list", { name: "Queued messages" });
  expect(
    within(queue).getByText("Couldn't steer; queued · a tool is still running"),
  ).toBeTruthy();
});

test("Esc stops the turn from an empty box and pauses the queue, which waits for Resume", async () => {
  const client = await open(
    one({
      id: "c1",
      title: "Limiter",
      activity: "working",
      queue: [{ id: "q1", text: "then add tests" }],
    }),
  );
  // With a draft in the box, Esc is not a stop.
  type("a draft", "Queue for Codex");
  fireEvent.keyDown(composer("Queue for Codex"), { key: "Escape" });
  expect((await client.openChat("c1")).chat.activity).toBe("working");
  type("", "Queue for Codex");
  fireEvent.keyDown(composer("Queue for Codex"), { key: "Escape" });
  expect(
    await screen.findByText(
      "You stopped this turn. Edits already made are kept.",
    ),
  ).toBeTruthy();
  // The queue shows it is paused.
  expect(queueHead(/^Queued \d+ · Paused$/)).toBeTruthy();
  expect(screen.getByText("then add tests")).toBeTruthy();
  expect((await client.openChat("c1")).chat.activity).toBe("interrupted");
  fireEvent.click(button("Resume"));
  await waitFor(() => expect(screen.queryByText(/· Paused$/)).toBeNull());
});

test("Esc is not a stop from a request or just after closing a menu; Stop leaves focus in the box", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "working" }, [approval]),
  );
  const box = () =>
    document.querySelector<HTMLTextAreaElement>(".chat-composer textarea")!;
  const stillWorking = async () =>
    expect((await client.openChat("c1")).chat.activity).toBe("working");
  fireEvent.keyDown(button("Allow once"), { key: "Escape" });
  await stillWorking();
  // A menu takes the first Esc; the second, a moment later, is the same habit.
  const menu = document.createElement("div");
  menu.setAttribute("role", "menu");
  document.body.append(menu);
  fireEvent.keyDown(box(), { key: "Escape" });
  menu.remove();
  fireEvent.keyDown(box(), { key: "Escape" });
  await stillWorking();
  fireEvent.click(button("Stop"));
  expect(document.activeElement).toBe(box());
});

test("Stop waits while stopping and is the retry once the stop is not confirmed", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "working", stopping: true }),
  );
  expect(button("Stop")).toHaveProperty("disabled", true);
  // Send waits for the turn to end.
  type("next", "Message Codex");
  expect(button("Send")).toHaveProperty("disabled", true);
  act(() =>
    client.patch("c1", {
      stopping: false,
      problem: { kind: "stop_unconfirmed" },
    }),
  );
  expect(
    await screen.findByText(/may still be running and changing files/),
  ).toBeTruthy();
  noButton("Check again");
  expect(button("Stop")).toHaveProperty("disabled", false);
});

test("Stop retries a pending harness shutdown after the Chat goes idle", async () => {
  const stop = vi.fn(async () => {
    client.patch("c1", { problem: null, can_retry_stop: false });
  });
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "working" }),
    undefined,
    { wrapClient: (client) => ({ ...client, stop }) },
  );
  expect(button("Stop")).toBeTruthy();
  act(() =>
    client.patch("c1", {
      activity: "idle",
      problem: { kind: "stop_unconfirmed" },
      can_retry_stop: true,
    }),
  );
  expect(
    await screen.findByText(/may still be running and changing files/),
  ).toBeTruthy();
  expect(working()).toBeUndefined();
  expect(button("Stop again")).toBeTruthy();
  fireEvent.click(button("Stop"));
  expect(stop).toHaveBeenCalledWith("c1");
  await waitFor(() => noButton("Stop"));

  act(() => client.patch("c1", { problem: { kind: "stop_unconfirmed" } }));
  expect(
    await screen.findByText(/may still be running and changing files/),
  ).toBeTruthy();
  noButton("Stop");
  noButton("Stop again");
});

test("Send now sends one queued message and keeps the other held for editing", async () => {
  const client = await open(
    one({
      id: "c1",
      title: "Limiter",
      queue_paused: true,
      queue: [
        { id: "q1", text: "then add tests" },
        { id: "q2", text: "and a changelog entry" },
      ],
    }),
  );
  type("draft");
  const second = screen.getByText("and a changelog entry").closest("li");
  if (!second) throw new Error("no card");
  fireEvent.click(
    within(second).getByRole("button", { name: "Edit in the message box" }),
  );
  await waitFor(() =>
    expect(composer()).toHaveProperty(
      "value",
      "draft\n\nand a changelog entry",
    ),
  );
  expect(await within(second).findByText("Editing")).toBeTruthy();
  expect(within(second).queryByRole("button", { name: "Send now" })).toBeNull();

  fireEvent.click(button("Send now"));
  expect(
    await screen.findByText("then add tests", { selector: ".chat-you *" }),
  ).toBeTruthy();
  const { chat } = await client.openChat("c1");
  expect(chat.queue).toEqual([
    { id: "q2", text: "and a changelog entry", editing: true },
  ]);
  expect(chat.queue_paused).toBe(true);
});

test("editing a queued message appends its text and saved files to the current draft", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "working" }),
  );
  const file = new File(["saved"], "notes.txt", { type: "text/plain" });
  const snapshot = {
    name: "notes.txt",
    dataUrl: "data:text/plain;base64,c2F2ZWQ=",
  };
  const draft = new File(["draft"], "draft.txt", { type: "text/plain" });
  const box = () => composer("Queue for Codex");
  fireEvent.change(screen.getByLabelText("Choose files to attach"), {
    target: { files: [file] },
  });
  type("Queued text", "Queue for Codex");
  await waitFor(() =>
    expect(button("Queue")).toHaveProperty("disabled", false),
  );
  fireEvent.keyDown(box(), { key: "Enter" });
  const queue = await screen.findByRole("list", { name: "Queued messages" });
  expect(within(queue).getByText("Queued text")).toBeTruthy();
  expect(within(queue).getByRole("img", { name: "1 file" })).toBeTruthy();
  const queuedId = (await client.openChat("c1")).chat.queue[0]?.id;
  type("Existing draft", "Queue for Codex");
  fireEvent.change(screen.getByLabelText("Choose files to attach"), {
    target: { files: [draft] },
  });
  fireEvent.click(
    within(queue).getByRole("button", { name: "Edit in the message box" }),
  );
  await screen.findByRole("button", { name: "Remove notes.txt" });
  expect(box()).toHaveProperty("value", "Existing draft\n\nQueued text");
  const send = vi.spyOn(client, "send");
  await waitFor(() =>
    expect(button("Queue")).toHaveProperty("disabled", false),
  );
  const edited = box();
  expect(document.activeElement).toBe(edited);
  expect(edited).toHaveProperty(
    "selectionStart",
    "Existing draft\n\nQueued text".length,
  );
  expect(edited).toHaveProperty(
    "selectionEnd",
    "Existing draft\n\nQueued text".length,
  );
  steerNow();
  expect(send).toHaveBeenCalledWith(
    "c1",
    "Existing draft\n\nQueued text",
    [],
    [
      { name: "draft.txt", dataUrl: "data:text/plain;base64,ZHJhZnQ=" },
      snapshot,
    ],
    { messageIds: [queuedId], commandId: expect.any(String) },
  );
  await waitFor(async () =>
    expect((await client.openChat("c1")).chat.queue).toEqual([]),
  );
});

test("editing queued input waits for the draft submission that is still saving", async () => {
  const client = await open(
    one({
      id: "c1",
      title: "Limiter",
      queue: [{ id: "q1", text: "Edit this message" }],
      queue_paused: true,
    }),
  );
  let finishSaving!: () => void;
  const saving = new Promise<void>((resolve) => {
    finishSaving = resolve;
  });
  vi.spyOn(client, "send").mockReturnValueOnce(saving);
  type("Sending this draft");
  fireEvent.click(button("Send"));
  await act(async () => {
    fireEvent.click(button("Edit in the message box"));
  });
  expect(composer()).toHaveProperty("value", "Sending this draft");
  await act(async () => finishSaving());
  expect(composer()).toHaveProperty("value", "Edit this message");
});

test("a queued edit is recovered after navigation and a lost acknowledgement", async () => {
  const client = await open([
    ...one({ id: "c1", title: "Limiter", queue_paused: true }),
    ...one({ id: "c2", title: "Other" }),
  ]);
  const files = [
    { name: "notes.txt", dataUrl: "data:text/plain;base64,c2F2ZWQ=" },
  ];
  await act(async () => client.queue("c1", "Queued caption", [], files));
  const prepare = client.editQueued;
  let finishPreparing!: () => void;
  const preparing = new Promise<void>((resolve) => {
    finishPreparing = resolve;
  });
  vi.spyOn(client, "editQueued").mockImplementationOnce(async (...args) => {
    const payload = await prepare(...args);
    await preparing;
    return payload;
  });
  const acknowledge = client.confirmQueueEdit;
  let confirmation:
    | {
        caption: string | undefined;
        removalDisabled: boolean | undefined;
        accepted: boolean;
      }
    | undefined;
  const confirm = vi
    .spyOn(client, "confirmQueueEdit")
    .mockImplementationOnce(async (...args) => {
      const caption =
        screen.queryAllByLabelText<HTMLTextAreaElement>("Message Codex")[0]
          ?.value;
      const removalDisabled = screen
        .queryAllByRole("button", { name: "Remove notes.txt" })[0]
        ?.matches(":disabled");
      const accepted = await acknowledge(...args);
      confirmation = { caption, removalDisabled, accepted };
      throw new Error("Acknowledgement lost");
    });
  type("Draft caption");
  fireEvent.click(button("Edit in the message box"));
  fireEvent.click(button(/^Other/));
  await screen.findByRole("heading", { name: "Other" });
  await act(async () => finishPreparing());
  expect((await client.openChat("c1")).chat.queue).toHaveLength(1);
  expect(confirm).not.toHaveBeenCalled();
  fireEvent.click(button(/^Limiter/));
  await screen.findByRole("heading", { name: "Limiter" });

  const retry = await screen.findByRole("button", { name: "Retry queue edit" });
  expect(confirmation).toEqual({
    caption: "Draft caption\n\nQueued caption",
    removalDisabled: true,
    accepted: true,
  });
  const held = (await client.openChat("c1")).chat.queue;
  expect(held).toEqual([
    expect.objectContaining({ text: "Queued caption", editing: true }),
  ]);
  expect(composer()).toHaveProperty("value", "Draft caption\n\nQueued caption");
  expect(composer()).toHaveProperty("readOnly", true);
  expect(button("Send")).toHaveProperty("disabled", true);
  act(() => retry.focus());
  fireEvent.click(retry);

  await waitFor(() => {
    expect(composer()).toHaveProperty(
      "value",
      "Draft caption\n\nQueued caption",
    );
    expect(button("Remove notes.txt")).toBeTruthy();
    expect(button("Send")).toHaveProperty("disabled", false);
  });
  expect(document.activeElement).toBe(composer());
  expect(confirm.mock.calls[1]).toEqual(confirm.mock.calls[0]);
  expect(
    (await client.openChat("c1")).items.filter((item) => item.kind === "user"),
  ).toHaveLength(0);
  const save = client.send;
  const send = vi
    .spyOn(client, "send")
    .mockImplementationOnce(async (...args) => {
      await save(...args);
      throw new Error("Save acknowledgement lost");
    });
  fireEvent.click(button("Send"));
  expect(send).toHaveBeenCalledWith(
    "c1",
    "Draft caption\n\nQueued caption",
    [],
    files,
    { messageIds: [held[0]?.id], commandId: expect.any(String) },
  );
  const check = vi.spyOn(client, "checkQueueEdits");
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(composer("Queue for Codex")).toHaveProperty("value", ""),
  );
  expect(check).toHaveBeenCalledWith(
    "c1",
    [send.mock.calls[0]?.[4]?.commandId],
    [],
  );
  expect(send).toHaveBeenCalledTimes(1);
  const { chat, items } = await client.openChat("c1");
  expect(chat.queue).toEqual([]);
  expect(items.filter((item) => item.kind === "user")).toHaveLength(1);
});

test.each([false, true])(
  "a changed draft reconciles a lost queue save after navigation (late receipt: %s)",
  async (lateReceipt) => {
    const client = await open([
      ...one({ id: "c1", title: "Limiter", queue_paused: true }),
      ...one({ id: "c2", title: "Other" }),
    ]);
    await act(async () => client.queue("c1", "Original text"));
    fireEvent.click(button("Edit in the message box"));
    await waitFor(() =>
      expect(composer()).toHaveProperty("value", "Original text"),
    );
    await waitFor(() =>
      expect(button("Send")).toHaveProperty("disabled", false),
    );
    const save = client.send;
    const send = vi
      .spyOn(client, "send")
      .mockImplementationOnce(async (...args) => {
        await save(...args);
        throw new Error("Save acknowledgement lost");
      });
    fireEvent.click(button("Send"));
    await screen.findByRole("button", { name: "Retry" });
    fireEvent.click(button(/^Other/));
    await screen.findByRole("heading", { name: "Other" });
    fireEvent.click(button(/^Limiter/));
    await screen.findByRole("heading", { name: "Limiter" });

    type("New wording", "Queue for Codex");
    if (lateReceipt) {
      vi.spyOn(client, "checkQueueEdits").mockResolvedValueOnce({
        saved: [],
        removed: [],
      });
      steerNow();
      const retry = await screen.findByRole("button", { name: "Retry" });
      expect(send).toHaveBeenCalledTimes(2);
      fireEvent.click(retry);
    } else {
      steerNow();
    }
    expect(
      await screen.findByText(
        "The earlier message was already saved. Your edited draft is ready to send.",
      ),
    ).toBeTruthy();
    const sentAttempts = lateReceipt ? 2 : 1;
    expect(send).toHaveBeenCalledTimes(sentAttempts);
    const box = composer("Queue for Codex");
    expect(box).toHaveProperty("value", "New wording");
    await waitFor(() =>
      expect(button("Queue")).toHaveProperty("disabled", false),
    );
    steerNow();
    expect(send.mock.calls[sentAttempts]).toEqual(["c1", "New wording", []]);
  },
);

test.each([false, true])(
  "editing the next queued message reconciles a committed save first (later edits: %s)",
  async (edited) => {
    const client = await open(
      one({ id: "c1", title: "Limiter", queue_paused: true }),
    );
    const firstFile = {
      name: "first.txt",
      dataUrl: "data:text/plain;base64,b25l",
    };
    const nextFile = {
      name: "next.txt",
      dataUrl: "data:text/plain;base64,dHdv",
    };
    await act(async () => {
      await client.queue("c1", "First caption", [], [firstFile]);
      await client.queue("c1", "Next caption", [], [nextFile]);
    });
    const [editFirst] = screen.getAllByRole("button", {
      name: "Edit in the message box",
    });
    if (!editFirst) throw new Error("Missing first queue edit.");
    fireEvent.click(editFirst);
    await waitFor(() =>
      expect(button("Send")).toHaveProperty("disabled", false),
    );
    const save = client.send;
    const send = vi
      .spyOn(client, "send")
      .mockImplementationOnce(async (...args) => {
        await save(...args);
        throw new Error("Save acknowledgement lost");
      });
    fireEvent.click(button("Send"));
    await screen.findByRole("button", { name: "Retry" });
    if (edited) type("Revised caption", "Queue for Codex");

    const check = client.checkQueueEdits;
    const checkReceipts = vi.spyOn(client, "checkQueueEdits");
    if (!edited) {
      checkReceipts.mockResolvedValueOnce({ saved: [], removed: [] });
      fireEvent.click(button("Edit in the message box"));
      expect(
        await screen.findByText(
          "Send the previous edit before editing another queued message.",
        ),
      ).toBeTruthy();
      expect(composer("Queue for Codex")).toHaveProperty(
        "value",
        "First caption",
      );
    }
    let finish!: () => void;
    const checking = new Promise<void>((resolve) => {
      finish = resolve;
    });
    checkReceipts.mockImplementationOnce(async (...args) => {
      await checking;
      return check(...args);
    });
    fireEvent.click(button("Edit in the message box"));
    expect(button("Remove from queue")).toHaveProperty("disabled", true);
    await act(async () => finish());
    expect(send).toHaveBeenCalledTimes(1);
    expect(
      screen.queryByRole("button", { name: "Remove first.txt" }),
    ).toBeNull();

    if (edited) {
      expect(
        await screen.findByText(
          "The earlier message was already saved. Your edited draft is ready to send.",
        ),
      ).toBeTruthy();
      expect(composer("Queue for Codex")).toHaveProperty(
        "value",
        "Revised caption",
      );
      const [next] = (await client.openChat("c1")).chat.queue;
      expect(next?.text).toBe("Next caption");
      expect(next?.editing).toBeFalsy();
      fireEvent.click(button("Edit in the message box"));
    }
    const nextText = edited
      ? "Revised caption\n\nNext caption"
      : "Next caption";
    await waitFor(() =>
      expect(composer("Queue for Codex")).toHaveProperty("value", nextText),
    );
    await waitFor(() =>
      expect(button("Queue")).toHaveProperty("disabled", false),
    );
    expect(button("Remove from queue")).toHaveProperty("disabled", false);
    steerNow();
    await waitFor(() => expect(send).toHaveBeenCalledTimes(2));
    expect(send.mock.calls[1]?.[1]).toBe(nextText);
    expect(send.mock.calls[1]?.[3]).toEqual([nextFile]);
  },
);

test("a saved queue edit reopens and a lost Remove reply leaves its draft usable", async () => {
  const client = await open(one({ id: "c1", title: "Limiter" }));
  const file = {
    name: "notes.txt",
    dataUrl: "data:text/plain;base64,c2F2ZWQ=",
  };
  await act(async () => {
    await client.queue("c1", "Original text", [], [file]);
    const held = (await client.openChat("c1")).chat.queue[0];
    if (!held) throw new Error("The queued input is missing.");
    await client.confirmQueueEdit("c1", held.id, "earlier-edit");
  });
  const queue = await screen.findByRole("list", { name: "Queued messages" });
  expect(within(queue).getByText("Editing")).toBeTruthy();
  expect(within(queue).getByText("Original text")).toBeTruthy();
  expect(within(queue).getByRole("img", { name: "1 file" })).toBeTruthy();
  expect(within(queue).queryByRole("button", { name: "Send now" })).toBeNull();
  expect(composer()).toHaveProperty("value", "");
  fireEvent.click(
    within(queue).getByRole("button", { name: "Edit in the message box" }),
  );
  await waitFor(() => expect(composer()).toHaveProperty("readOnly", false));
  expect(composer()).toHaveProperty("value", "Original text");
  expect(button("Remove notes.txt")).toBeTruthy();
  const remove = client.removeQueued;
  const removeQueued = vi
    .spyOn(client, "removeQueued")
    .mockImplementationOnce(async (...args) => {
      await remove(...args);
      throw new Error("Remove acknowledgement lost");
    });
  fireEvent.click(
    within(queue).getByRole("button", { name: "Remove from queue" }),
  );
  await screen.findByRole("button", { name: "Retry" });
  expect((await client.openChat("c1")).chat.queue).toEqual([]);

  const send = vi.spyOn(client, "send");
  fireEvent.click(button("Send"));
  await waitFor(() =>
    expect(send).toHaveBeenCalledWith("c1", "Original text", [], [file]),
  );
  expect(removeQueued).toHaveBeenCalledTimes(1);
});

test("a pending queue edit does not duplicate a queued message sent before confirmation", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", queue_paused: true }),
  );
  const file = {
    name: "notes.txt",
    dataUrl: "data:text/plain;base64,c2F2ZWQ=",
  };
  await act(async () => client.queue("c1", "Queued caption", [], [file]));
  const confirm = client.confirmQueueEdit;
  let finishConfirming!: () => void;
  const waiting = new Promise<void>((resolve) => {
    finishConfirming = resolve;
  });
  const pending = vi
    .spyOn(client, "confirmQueueEdit")
    .mockImplementationOnce(async (...args) => {
      await waiting;
      return confirm(...args);
    });
  type("Draft caption");
  fireEvent.click(button("Edit in the message box"));
  await waitFor(() => expect(pending).toHaveBeenCalledOnce());
  fireEvent.click(button("Send now"));
  await screen.findByText("Queued caption", { selector: ".chat-you *" });
  await act(async () => finishConfirming());
  expect(composer("Queue for Codex")).toHaveProperty("value", "Draft caption");
  noButton("Remove notes.txt");
  expect(
    (await client.openChat("c1")).items.filter((item) => item.kind === "user"),
  ).toHaveLength(1);
});

test.each(["send", "queue"] as const)(
  "a pending %s keeps one locked draft across Chat navigation and clears it together",
  async (submit) => {
    const client = await open([
      ...one({ id: "c1", title: "Limiter", activity: "working" }),
      ...one({ id: "c2", title: "Other" }),
    ]);
    let finishSaving!: () => void;
    const saving = new Promise<void>((resolve) => {
      finishSaving = resolve;
    });
    const save = vi.spyOn(client, submit).mockReturnValue(saving);
    const box = () => composer("Queue for Codex");
    type("Original caption", "Queue for Codex");
    fireEvent.change(screen.getByLabelText("Choose files to attach"), {
      target: {
        files: [new File(["one"], "original.txt", { type: "text/plain" })],
      },
    });
    await waitFor(() =>
      expect(button("Queue")).toHaveProperty("disabled", false),
    );
    fireEvent.keyDown(box(), { key: "Enter", ctrlKey: submit === "send" });
    expect(save).toHaveBeenCalledTimes(1);

    fireEvent.click(button(/^Other/));
    await screen.findByRole("heading", { name: "Other" });
    fireEvent.click(button(/^Limiter/));
    await screen.findByRole("heading", { name: "Limiter" });
    expect(box()).toHaveProperty("readOnly", true);
    expect(box()).toHaveProperty("value", "Original caption");
    type("Late edit", "Queue for Codex");
    fireEvent.paste(box(), {
      clipboardData: {
        files: [new File(["two"], "late.txt", { type: "text/plain" })],
      },
    });
    fireEvent.keyDown(box(), { key: "Enter", ctrlKey: submit === "send" });
    expect(save).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("late.txt")).toBeNull();
    expect(box()).toHaveProperty("value", "Original caption");
    expect(button("Remove original.txt")).toHaveProperty("disabled", true);

    await act(async () => finishSaving());
    expect(box()).toHaveProperty("readOnly", false);
    expect(box()).toHaveProperty("value", "");
    expect(screen.queryByText("original.txt")).toBeNull();
  },
);

test("the first Chat message asks the system for notifications once, and not when Chat notifications are off", async () => {
  const permission = vi
    .spyOn(notificationClient, "permission")
    .mockResolvedValue({ state: "not_asked", reported: true, settings: true });
  const ask = vi
    .spyOn(notificationClient, "ask")
    .mockResolvedValue({ state: "allowed", reported: true, settings: true });
  const client = await open(one({ id: "c1", title: "Limiter" }));
  vi.spyOn(client, "createChat").mockReturnValue(new Promise(() => {}));
  const description = "Describe a task or ask a question";
  const send = async (text: string) => {
    fireEvent.click(button("New Chat"));
    type(text, description);
    await waitFor(() =>
      expect(button("Start Chat")).toHaveProperty("disabled", false),
    );
    fireEvent.keyDown(composer(description), { key: "Enter" });
  };
  setPreference("notifyChats", false);
  await send("Quiet");
  await act(async () => {});
  expect(ask).not.toHaveBeenCalled();
  cleanup();
  resetNotificationPermission();
  localStorage.clear();
  const again = await open(one({ id: "c1", title: "Limiter" }));
  vi.spyOn(again, "createChat").mockReturnValue(new Promise(() => {}));
  await send("Loud");
  await waitFor(() => expect(ask).toHaveBeenCalledTimes(1));
  expect(permission).toHaveBeenCalled();
});

test("New Chat keeps a pending first message and its retry identity across navigation", async () => {
  const client = await open(one({ id: "c1", title: "Limiter" }));
  client.projectCheckouts = [
    { project: { id: "p1", title: "Storefront" }, path: "/work/storefront" },
  ];
  let rejectCreate!: (reason: Error) => void;
  const creating = new Promise<never>((_, reject) => {
    rejectCreate = reject;
  });
  const create = vi.spyOn(client, "createChat").mockReturnValueOnce(creating);
  fireEvent.click(button("New Chat"));
  fireEvent.keyDown(button("Scratch folder"), { key: "Enter" });
  fireEvent.click(
    await screen.findByRole("menuitem", {
      name: "Storefront /work/storefront",
    }),
  );
  expect(button("Folder: /work/storefront")).toBeTruthy();
  const description = "Describe a task or ask a question";
  const box = () => composer(description);
  type("First caption", description);
  fireEvent.change(screen.getByLabelText("Choose files to attach"), {
    target: { files: [new File(["one"], "first.txt", { type: "text/plain" })] },
  });
  await waitFor(() =>
    expect(button("Start Chat")).toHaveProperty("disabled", false),
  );
  fireEvent.keyDown(box(), { key: "Enter" });
  expect(create).toHaveBeenCalledTimes(1);
  expect(create.mock.calls[0]?.[0].folder).toBe("/work/storefront");

  fireEvent.click(button(/^Limiter/));
  await screen.findByRole("heading", { name: "Limiter" });
  fireEvent.click(button("New Chat"));
  await screen.findByRole("heading", { name: "What should we work on?" });
  expect(box()).toHaveProperty("readOnly", true);
  expect(button("Folder: /work/storefront")).toBeTruthy();
  expect(box()).toHaveProperty("value", "First caption");
  expect(button("Remove first.txt")).toHaveProperty("disabled", true);
  fireEvent.keyDown(box(), { key: "Enter" });
  expect(create).toHaveBeenCalledTimes(1);
  await act(async () => rejectCreate(new Error("The first reply was lost")));

  await waitFor(() =>
    expect(button("Start Chat")).toHaveProperty("disabled", false),
  );
  fireEvent.keyDown(box(), { key: "Enter" });
  expect(create.mock.calls[1]).toEqual(create.mock.calls[0]);
  await screen.findByRole("heading", { name: "First caption" });
  fireEvent.click(button("New Chat"));
  expect(box()).toHaveProperty("value", "");
  noButton("Remove first.txt");
});

test.each([
  "retry",
  "retry after a lost reply",
  "send unchanged",
  "send an edit",
  "choose another folder",
])(
  "New Chat keeps the draft after a worktree launch failure and can %s",
  async (action) => {
    const client = await open(one({ id: "c1", title: "Limiter" }));
    client.projectCheckouts = [
      { project: { id: "p1", title: "Storefront" }, path: "/work/storefront" },
    ];
    vi.spyOn(client, "worktreeBranchChoices").mockResolvedValue({
      default_ref: "refs/heads/main",
      local_branches: ["main", "release"],
    });
    const prepared = "/worktrees/storefront/experiment";
    const worktreeId = "36b18bc7-470b-4b8d-be22-3f432479bc83";
    const createChat = client.createChat;
    let releaseRetry!: () => void;
    const canRetry = new Promise<void>((resolve) => {
      releaseRetry = resolve;
    });
    const create = vi
      .spyOn(client, "createChat")
      .mockRejectedValueOnce(
        new ChatError("failed", "Install the missing harness dependency", {
          id: worktreeId,
          path: prepared,
        }),
      )
      .mockImplementationOnce(async (request) => {
        await canRetry;
        if (action === "retry after a lost reply")
          throw new ChatError("contact_lost", "The retry reply was lost.");
        return createChat(request);
      });

    fireEvent.click(button("New Chat"));
    expect(screen.queryByRole("checkbox", { name: "New worktree" })).toBeNull();
    fireEvent.keyDown(button("Scratch folder"), { key: "Enter" });
    fireEvent.click(
      await screen.findByRole("menuitem", {
        name: "Storefront /work/storefront",
      }),
    );
    const checkbox = await screen.findByRole("checkbox", {
      name: "New worktree",
    });
    expect(checkbox).toHaveProperty("checked", false);
    fireEvent.click(checkbox);
    fireEvent.click(button("Worktree options: From main"));
    expect(button("Branch from").textContent).toBe("main");
    fireEvent.click(button("Branch from"));
    fireEvent.click(await screen.findByRole("option", { name: "release" }));
    fireEvent.change(screen.getByLabelText("Branch name"), {
      target: { value: "ticketd/experiment" },
    });
    fireEvent.keyDown(screen.getByLabelText("Branch name"), { key: "Escape" });

    const description = "Describe a task or ask a question";
    type("First prompt stays", description);
    await waitFor(() =>
      expect(button("Start Chat")).toHaveProperty("disabled", false),
    );
    fireEvent.click(button("Start Chat"));
    const retry = await screen.findByRole("button", { name: "Retry" });
    expect(
      screen.getByText(
        /Install the missing harness dependency.*Retry uses the saved prompt and worktree/,
      ),
    ).toBeTruthy();
    expect(button(`Folder: ${prepared}`).textContent).toContain("experiment");
    expect(screen.queryByRole("checkbox", { name: "New worktree" })).toBeNull();
    expect(composer(description)).toHaveProperty("value", "First prompt stays");
    expect(create.mock.calls[0]?.[0].new_worktree).toEqual({
      base_ref: "refs/heads/release",
      branch: "ticketd/experiment",
    });
    if (action === "choose another folder") {
      openMenu(`Folder: ${prepared}`);
      fireEvent.click(
        await screen.findByRole("menuitem", {
          name: "Storefront /work/storefront",
        }),
      );
      expect(button("Folder: /work/storefront")).toBeTruthy();
      expect(
        await screen.findByRole("checkbox", { name: "New worktree" }),
      ).toHaveProperty("checked", false);
      expect(composer(description)).toHaveProperty(
        "value",
        "First prompt stays",
      );
    }
    if (action === "send an edit") type("An edited prompt", description);
    const exactRetry =
      action === "retry" || action === "retry after a lost reply";
    fireEvent.click(exactRetry ? retry : button("Start Chat"));
    if (action !== "choose another folder") {
      expect(screen.getByText("Starting the Chat…")).toBeTruthy();
    }
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
    await act(async () => releaseRetry());
    if (action === "retry after a lost reply") {
      const again = await screen.findByRole("button", { name: "Retry" });
      expect(button(`Folder: ${prepared}`).textContent).toContain("experiment");
      expect(composer(description)).toHaveProperty(
        "value",
        "First prompt stays",
      );
      fireEvent.click(again);
    }
    await screen.findByRole("heading", {
      name:
        action === "send an edit" ? "An edited prompt" : "First prompt stays",
    });
    const sent = create.mock.calls[1]?.[0];
    if (exactRetry || action === "send unchanged") {
      expect(sent).toEqual(create.mock.calls[0]?.[0]);
      if (action === "retry after a lost reply")
        expect(create.mock.calls[2]?.[0]).toEqual(sent);
    } else {
      expect(sent?.new_worktree).toBeUndefined();
      expect(sent?.command_id).not.toBe(create.mock.calls[0]?.[0]?.command_id);
      expect(sent?.folder).toBe(
        action === "send an edit" ? prepared : "/work/storefront",
      );
      expect(sent?.worktree_id).toBe(
        action === "send an edit" ? worktreeId : undefined,
      );
    }
  },
);

test("New Chat can disable worktree creation after branch refresh fails", async () => {
  const signal = fakeChangeSignal();
  const client = await open([], undefined, { signal });
  client.projectCheckouts = [
    { project: { id: "p1", title: "Storefront" }, path: "/work/storefront" },
  ];
  const choices = vi.spyOn(client, "worktreeBranchChoices").mockResolvedValue({
    default_ref: "refs/heads/main",
    local_branches: ["main"],
  });

  openMenu("Scratch folder");
  fireEvent.click(
    await screen.findByRole("menuitem", {
      name: "Storefront /work/storefront",
    }),
  );
  const checkbox = await screen.findByRole("checkbox", {
    name: "New worktree",
  });
  fireEvent.click(checkbox);
  fireEvent.click(button("Worktree options: From main"));
  fireEvent.change(screen.getByLabelText("Branch name"), {
    target: { value: "" },
  });
  fireEvent.keyDown(screen.getByLabelText("Branch name"), { key: "Escape" });
  type("Review the checkout", "Describe a task or ask a question");
  expect(button("Start Chat")).toHaveProperty("disabled", true);

  choices.mockRejectedValue(new Error("Could not read local refs"));
  await act(async () => signal.change());
  expect(choices).toHaveBeenCalledTimes(2);
  fireEvent.click(button("Worktree options: From main"));
  expect(button("Branch from")).toHaveProperty("disabled", true);
  expect(screen.getByLabelText("Branch name")).toHaveProperty("value", "");
  fireEvent.keyDown(screen.getByLabelText("Branch name"), { key: "Escape" });
  fireEvent.click(checkbox);
  expect(button("Start Chat")).toHaveProperty("disabled", false);
});

test("an edited New Chat uses current harness picks after reopening the draft", async () => {
  const client = await open(one({ id: "c1", title: "Limiter" }));
  const allHarnesses = await client.harnesses();
  const harness = allHarnesses.find((item) => item.usable);
  if (!harness) throw new Error("Missing a usable harness.");
  const initialOptions = client.harnessOptions;
  const { models } = await initialOptions(harness.id);
  const firstModel = models.find((model) => model.is_default);
  if (!firstModel) throw new Error("Missing the starting model.");
  let modelChanged = false;
  let freshOptionsRead = false;
  vi.spyOn(client, "harnessOptions").mockImplementation(async (harness) => {
    const original = await initialOptions(harness);
    freshOptionsRead ||= modelChanged;
    return modelChanged
      ? {
          ...original,
          models: [{ ...firstModel, id: "updated", label: "Updated model" }],
        }
      : original;
  });
  const create = vi
    .spyOn(client, "createChat")
    .mockRejectedValueOnce(new Error("Create failed"));
  fireEvent.click(button("New Chat"));
  await screen.findByRole("button", {
    name: new RegExp(harness.name + ", model"),
  });
  type("First attempt", "Describe a task or ask a question");
  fireEvent.click(button("Start Chat"));
  await screen.findByRole("button", { name: "Retry" });
  expect(create.mock.calls[0]?.[0].model).toBe(firstModel.id);

  modelChanged = true;
  client.setHarnesses(
    allHarnesses.map((item) => ({
      id: item.id,
      name: item.name,
      status: item.status,
      version:
        item.id === harness.id ? "2.0.0-updated" : (item.version ?? null),
    })),
  );
  fireEvent.click(button(/^Limiter/));
  await screen.findByRole("heading", { name: "Limiter" });
  fireEvent.click(button("New Chat"));
  await waitFor(() => expect(freshOptionsRead).toBe(true));
  await act(async () => {});
  type("Edited attempt", "Describe a task or ask a question");
  fireEvent.click(button("Start Chat"));
  expect(create.mock.calls[1]?.[0].model).toBe("updated");
  expect(create.mock.calls[1]?.[0].command_id).not.toBe(
    create.mock.calls[0]?.[0].command_id,
  );
});

test.each(["unchanged", "model changed", "harness changed"])(
  "ordinary Send after a lost New Chat reply and a probe (%s)",
  async (choice) => {
    localStorage.clear();
    const client = await open(one({ id: "c1", title: "Limiter" }));
    client.setHarnesses([{ id: "codex", name: "Codex", status: "ready" }]);
    const probe = vi.spyOn(client, "harnesses");
    const initialOptions = client.harnessOptions;
    const failOptions = { current: true };
    vi.spyOn(client, "harnessOptions").mockImplementation(async (harness) => {
      if (failOptions.current) {
        throw new Error("Options unavailable");
      }
      return initialOptions(harness);
    });
    const save = client.createChat;
    const create = vi
      .spyOn(client, "createChat")
      .mockImplementationOnce(async (request) => {
        await save(request);
        throw new Error("The first reply was lost");
      });

    fireEvent.click(button("New Chat"));
    fireEvent.change(screen.getByLabelText("Choose files to attach"), {
      target: {
        files: [new File(["one"], "first.txt", { type: "text/plain" })],
      },
    });
    await waitFor(() =>
      expect(button("Start Chat")).toHaveProperty("disabled", false),
    );
    fireEvent.click(button("Start Chat"));
    await screen.findByRole("button", { name: "Retry" });
    const first = create.mock.calls[0]?.[0];
    expect(first?.model).toBeUndefined();
    expect(first?.attachments).toHaveLength(1);

    client.setHarnesses([
      { id: "claude-code", name: "Claude Code", status: "ready" },
      { id: "codex", name: "Codex", status: "ready" },
    ]);
    failOptions.current = false;
    const previousProbes = probe.mock.calls.length;
    fireEvent.click(button("New Chat"));
    await waitFor(() =>
      expect(probe.mock.calls.length).toBeGreaterThan(previousProbes),
    );
    const modelPicker = await screen.findByRole("button", {
      name: "Codex, model GPT-5.5 Codex, effort Medium",
    });
    if (choice === "model changed") {
      fireEvent.click(modelPicker);
      fireEvent.click(await screen.findByRole("radio", { name: "GPT-5.5" }));
    } else if (choice === "harness changed") {
      fireEvent.click(modelPicker);
      fireEvent.click(await screen.findByRole("tab", { name: "Claude Code" }));
    }
    fireEvent.click(button("Start Chat"));

    await screen.findByRole("heading", { name: "first.txt" });
    const second = create.mock.calls[1]?.[0];
    if (choice === "unchanged") {
      expect(second).toEqual(first);
      expect(client.created).toHaveLength(1);
    } else {
      expect(second?.command_id).not.toBe(first?.command_id);
      expect(client.created).toHaveLength(2);
      if (choice === "model changed") expect(second?.model).toBe("gpt-5.5");
      else expect(second?.harness_id).toBe("claude-code");
    }
  },
);

test("New Chat blocks Start Chat while harnessOptions is pending", async () => {
  localStorage.clear();
  const client = await open([]);
  client.setHarnesses([{ id: "codex", name: "Codex", status: "ready" }]);
  const initialOptions = client.harnessOptions;
  let resolveOptions!: () => void;
  const gate = new Promise<void>((resolve) => {
    resolveOptions = resolve;
  });
  const optionsSpy = vi
    .spyOn(client, "harnessOptions")
    .mockImplementation(async (harness) => {
      await gate;
      return initialOptions(harness);
    });
  const create = vi.spyOn(client, "createChat");

  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  await waitFor(() =>
    expect(optionsSpy).toHaveBeenCalledWith("codex", undefined),
  );
  type("Wait for options", "Describe a task or ask a question");
  expect((button("Start Chat") as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(button("Start Chat"));
  expect(create).not.toHaveBeenCalled();

  await act(async () => resolveOptions());
  await waitFor(() =>
    expect((button("Start Chat") as HTMLButtonElement).disabled).toBe(false),
  );
  fireEvent.click(button("Start Chat"));
  await waitFor(() => expect(create).toHaveBeenCalledTimes(1));
  expect(create.mock.calls[0]?.[0].model).toBe("gpt-5.5-codex");
});

test("Refresh models in New Chat retries failed harnessOptions even when path and version are unchanged", async () => {
  localStorage.clear();
  const client = await open([]);
  client.setHarnesses([
    {
      id: "codex",
      name: "Codex",
      status: "sign_in_unknown",
      path: "/usr/local/bin/codex",
      version: "0.177.4",
    },
  ]);
  let failOptions = true;
  const initialOptions = client.harnessOptions;
  const optionsSpy = vi
    .spyOn(client, "harnessOptions")
    .mockImplementation(async (harness) => {
      if (failOptions) throw new Error("Temporary failure");
      return initialOptions(harness);
    });

  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  await waitFor(() => expect(optionsSpy).toHaveBeenCalled());
  const before = optionsSpy.mock.calls.length;
  failOptions = false;
  fireEvent.click(await screen.findByRole("button", { name: /^Codex/ }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Refresh models" }),
  );
  await waitFor(() =>
    expect(optionsSpy.mock.calls.length).toBeGreaterThan(before),
  );
  expect(
    await screen.findByRole("button", {
      name: /Codex, model GPT-5\.5 Codex/,
    }),
  ).toBeTruthy();
});

test.each(["another Chat", "narrow list"])(
  "a late New Chat success leaves the current pane alone (%s)",
  async (target) => {
    const measure =
      target === "narrow list"
        ? vi
            .spyOn(HTMLElement.prototype, "clientWidth", "get")
            .mockReturnValue(600)
        : undefined;
    const client = await open(
      target === "narrow list" ? [] : one({ id: "c1", title: "Limiter" }),
    );
    measure?.mockRestore();
    const save = client.createChat;
    let finish!: () => void;
    const creating = new Promise<void>((resolve) => {
      finish = resolve;
    });
    vi.spyOn(client, "createChat").mockImplementationOnce(async (request) => {
      await creating;
      return save(request);
    });
    fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
    type("Create later", "Describe a task or ask a question");
    await waitFor(() =>
      expect(button("Start Chat")).toHaveProperty("disabled", false),
    );
    fireEvent.click(button("Start Chat"));
    if (target === "narrow list") fireEvent.click(button("Back to Chats"));
    else {
      fireEvent.click(button(/^Limiter/));
      await screen.findByRole("heading", { name: "Limiter" });
    }
    await act(async () => finish());
    expect(
      await screen.findByRole("button", { name: /^Create later/ }),
    ).toBeTruthy();
    if (target === "narrow list")
      expect(
        document.querySelector(".chats-workspace")?.getAttribute("data-single"),
      ).toBe("list");
    else expect(screen.getByRole("heading", { name: "Limiter" })).toBeTruthy();
  },
);

test.each([false, true])(
  "Retry after navigation opens the Chat whose create reply was lost (revised caption: %s)",
  async (revisedCaption) => {
    const client = await open(one({ id: "c1", title: "Limiter" }));
    client.projectCheckouts = [
      { project: { id: "p1", title: "Storefront" }, path: "/work/storefront" },
    ];
    const saved = client.createChat;
    const create = vi
      .spyOn(client, "createChat")
      .mockImplementationOnce(async (request) => {
        await saved(request);
        throw new Error("The first reply was lost");
      });
    fireEvent.click(button("New Chat"));
    fireEvent.keyDown(button("Scratch folder"), { key: "Enter" });
    fireEvent.click(
      await screen.findByRole("menuitem", {
        name: "Storefront /work/storefront",
      }),
    );
    expect(button("Folder: /work/storefront")).toBeTruthy();
    const description = "Describe a task or ask a question";
    type("First caption", description);
    fireEvent.change(screen.getByLabelText("Choose files to attach"), {
      target: {
        files: [new File(["one"], "first.txt", { type: "text/plain" })],
      },
    });
    await waitFor(() =>
      expect(button("Start Chat")).toHaveProperty("disabled", false),
    );
    fireEvent.click(button("Start Chat"));
    await screen.findByRole("button", { name: "Retry" });
    expect(create.mock.calls[0]?.[0].folder).toBe("/work/storefront");
    const nextCaption = revisedCaption ? "New work after the failed reply" : "";
    if (revisedCaption) type(nextCaption, description);
    fireEvent.change(screen.getByLabelText("Choose files to attach"), {
      target: {
        files: [new File(["two"], "next.txt", { type: "text/plain" })],
      },
    });
    await waitFor(() =>
      expect(button("Start Chat")).toHaveProperty("disabled", false),
    );

    fireEvent.click(button(/^Limiter/));
    await screen.findByRole("heading", { name: "Limiter" });
    fireEvent.click(button("New Chat"));
    expect(
      await screen.findByRole("button", { name: "Folder: /work/storefront" }),
    ).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
    expect(create.mock.calls[1]).toEqual(create.mock.calls[0]);
    await screen.findByRole("heading", { name: "First caption" });
    const matches = within(
      screen.getByRole("list", { name: "Chats" }),
    ).getAllByText("First caption");
    expect(matches).toHaveLength(1);
    fireEvent.click(button("New Chat"));
    expect(composer(description)).toHaveProperty("value", nextCaption);
    expect(button("Remove next.txt")).toBeTruthy();
    noButton("Remove first.txt");
    await waitFor(() =>
      expect(button("Start Chat")).toHaveProperty("disabled", false),
    );
    fireEvent.click(button("Start Chat"));
    expect(create.mock.calls[2]?.[0].message).toBe(nextCaption);
    expect(create.mock.calls[2]?.[0].attachments).toEqual([
      { name: "next.txt", dataUrl: "data:text/plain;base64,dHdv" },
    ]);
    expect(create.mock.calls[2]?.[0].command_id).not.toBe(
      create.mock.calls[0]?.[0].command_id,
    );
  },
);

test("post-Deny guidance gives way to Queue for an image that cannot steer", async () => {
  await open(
    one(
      {
        id: "c1",
        title: "Limiter",
        activity: "waiting",
        steering: { available: true, images_refused: true },
      },
      [approval],
    ),
  );
  fireEvent.click(button("Deny"));
  const guidance = "Tell Codex what to do instead";
  const box = await screen.findByLabelText(guidance);
  fireEvent.change(box, { target: { value: "Use what you have" } });
  expect(button("Queue")).toHaveProperty("disabled", false);

  const file = new File([screenshotBytes], "Screen.png", { type: "image/png" });
  fireEvent.paste(box, { clipboardData: { files: [file] } });
  expect(await screen.findByLabelText("Queue for Codex")).toBe(box);
  expect(button("Queue")).toHaveProperty("disabled", false);
  expect(box).toHaveProperty("value", "Use what you have");

  fireEvent.click(button("Remove Screen.png"));
  expect(await screen.findByLabelText(guidance)).toBe(box);
  expect(button("Queue")).toHaveProperty("disabled", false);
});

test("an image that the running turn cannot take can be queued for the next turn", async () => {
  await open(
    one({
      id: "c1",
      title: "Limiter",
      activity: "working",
      steering: { available: true, images_refused: true },
    }),
  );
  const file = new File([screenshotBytes], "Screen.png", { type: "image/png" });
  fireEvent.paste(composer("Queue for Codex"), {
    clipboardData: { files: [file] },
  });
  await waitFor(() =>
    expect(button("Queue")).toHaveProperty("disabled", false),
  );
  expect(composer("Queue for Codex")).toHaveProperty("value", "");
  fireEvent.click(button("Queue"));
  const queue = await screen.findByRole("list", { name: "Queued messages" });
  expect(within(queue).getByText("Screen.png")).toBeTruthy();
  expect(within(queue).queryByRole("button", { name: "Send now" })).toBeNull();
});

test("an approval's reason sets its `code spans` in mono, without the backticks", async () => {
  await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [
      {
        ...approval,
        reason: "Allow appending the `verified` line to hello.txt?",
      },
    ]),
  );
  const reason = document.querySelector(".chat-request-reason")!;
  expect(reason.textContent).toBe(
    "Allow appending the verified line to hello.txt?",
  );
  expect(within(reason as HTMLElement).getByText("verified").tagName).toBe(
    "CODE",
  );
});

test("a pending approval shows its command and working folder below the reason in the dock", async () => {
  await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [
      {
        ...approval,
        reason: "Allow installing the PagerDuty client?",
        folder: "/workspace/payment-retries/checks",
      },
    ]),
  );
  const request = screen.getByRole("group", {
    name: "Codex wants to run npm install @pagerduty/pdjs",
  });
  const command = within(request).getByText("npm install @pagerduty/pdjs");
  expect(command.closest("pre")).toBeTruthy();
  expect(
    within(request).getByText("Working folder").parentElement?.textContent,
  ).toContain("/workspace/payment-retries/checks");
  expect(
    within(request).getByRole("heading", {
      name: "Codex wants to run",
      description: "npm install @pagerduty/pdjs",
    }),
  ).toBeTruthy();
  const reason = within(request).getByText(
    "Allow installing the PagerDuty client?",
  );
  expect(request.getAttribute("aria-describedby")).toBe(reason.id);
  expect(reason.compareDocumentPosition(command)).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );
  const conversation = document.querySelector(".chat-scroll");
  expect(conversation?.textContent).not.toContain("npm install");
  // Typed text never answers an approval: the button keeps the turn's word.
  type("and pin the version", "Queue for Codex");
  expect(button("Queue")).toBeTruthy();
});

test("an approval is answered from the dock and leaves no receipt row of its own", async () => {
  await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [approval]),
  );
  fireEvent.click(button("Allow once"));
  // Its decision is told on the step it was asked for, never as a receipt.
  await waitFor(() =>
    expect(screen.queryByRole("group", { name: /wants to run/ })).toBeNull(),
  );
  expect(screen.queryByText(/Allowed ·/)).toBeNull();
  // Answering returns focus to the message box.
  expect(document.activeElement).toBe(composer("Queue for Codex"));
});

test("an approval names an unsaved sub-agent without linking to its missing view", async () => {
  await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [
      {
        ...approval,
        owner: "unsaved-agent",
        title: "wants to run",
      },
    ]),
  );
  const request = await screen.findByRole("group", {
    name: /Sub-agent wants to run/,
  });
  expect(screen.queryByText("Waiting for you")).toBeNull();
  expect(
    within(request).queryByRole("button", { name: "Sub-agent" }),
  ).toBeNull();
  fireEvent.click(within(request).getByRole("button", { name: "Allow once" }));
  await waitFor(() =>
    expect(
      screen.queryByRole("group", { name: /Sub-agent wants to run/ }),
    ).toBeNull(),
  );
});

test("a waiting Chat without a visible request shows its transcript status", async () => {
  await open(one({ id: "c1", title: "Limiter", activity: "waiting" }));
  expect(
    within(screen.getByLabelText("Conversation")).getByText("Waiting for you"),
  ).toBeTruthy();
});

test("Antigravity approval warnings stay with their choices when an answer needs retry", async () => {
  const reason = "Review the command before approving.";
  const allowWarning = "Adds a rule to always allow this command.";
  const denyWarning = "Adds a rule to always deny this command.";
  const options: typeof approval.options = [
    { id: "once", label: "Allow once", approval_scope: "allow_once" },
    { id: "provider-option-7", label: "Allow always", warning: allowWarning },
    { id: "provider-option-9", label: "Deny always", warning: denyWarning },
  ];
  const client = await open(
    one(
      {
        id: "c1",
        title: "Fixture Chat",
        activity: "waiting",
        harness: { id: "antigravity", name: "Antigravity" },
      },
      [{ ...approval, title: "Antigravity wants to run", reason, options }],
    ),
  );
  const request = screen.getByRole("group", {
    name: /^Antigravity wants to run/,
    description: reason,
  });
  const command = within(request).getByText("npm install @pagerduty/pdjs");
  const scroller = command.closest(".chat-approval-content");
  expect(scroller).not.toBeNull();
  expect(scroller?.contains(within(request).getByText(allowWarning))).toBe(
    true,
  );
  expect(request.querySelector('[data-slot="approval-footer"]')).toBeNull();
  const answer = vi
    .spyOn(client, "answer")
    .mockRejectedValueOnce(new Error("Disconnected"));
  const choices = within(request);
  expect(
    choices
      .getAllByRole("button")
      .map((choice) => choice.getAttribute("aria-keyshortcuts")),
  ).toEqual(["1", "2", "3"]);
  const seeWarnings = () => {
    expect(choices.getByText(allowWarning)).toBeTruthy();
    expect(choices.getByText(denyWarning)).toBeTruthy();
    expect(
      choices.getByRole("button", { name: "Allow once", description: /^$/ }),
    ).toBeTruthy();
    expect(
      choices.getByRole("button", {
        name: "Deny always",
        description: denyWarning,
      }),
    ).toBeTruthy();
    return choices.getByRole("button", {
      name: "Allow always",
      description: allowWarning,
    });
  };

  expect(answer).not.toHaveBeenCalled();
  fireEvent.click(seeWarnings());
  expect(await choices.findByText("Pick again to retry.")).toBeTruthy();
  fireEvent.click(seeWarnings());
  await waitFor(() =>
    expect(
      screen.queryByRole("group", { name: /^Antigravity wants to run/ }),
    ).toBeNull(),
  );
  expect(answer.mock.calls).toEqual([
    ["c1", "req-1", { option_id: "provider-option-7" }],
    ["c1", "req-1", { option_id: "provider-option-7" }],
  ]);
});

test("the approval split uses supplied scope even when a wider grant is first", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [
      {
        ...approval,
        options: [
          {
            id: "allow_for_session",
            label: "Allow for this session",
            approval_scope: "allow_for_session",
          },
          {
            id: "allow",
            label: "Allow once",
            approval_scope: "allow_once",
          },
          { id: "deny", label: "Deny", approval_scope: "deny_once" },
        ],
      },
    ]),
  );
  const answer = vi.spyOn(client, "answer");
  const user = userEvent.setup();
  const deny = button("Deny");
  const allowOnce = button("Allow once");
  const more = button("More ways to allow");

  noButton("Allow for this session");
  expect(deny.getAttribute("aria-keyshortcuts")).toBe("3");
  expect(allowOnce.getAttribute("aria-keyshortcuts")).toBe("2");
  deny.focus();
  await user.tab();
  expect(document.activeElement).toBe(allowOnce);
  await user.tab();
  expect(document.activeElement).toBe(more);
  await user.keyboard("2");
  expect(answer.mock.calls).toEqual([["c1", "req-1", { option_id: "allow" }]]);
});

test("native approval choices split by kind and send the opaque denial ID", async () => {
  const client = await open(
    one(
      {
        id: "c1",
        title: "Fixture Chat",
        activity: "waiting",
        harness: { id: "antigravity", name: "Antigravity" },
      },
      [
        {
          ...approval,
          title: "Antigravity wants to run",
          options: [
            {
              id: "option-31",
              label: "Always permit",
              approval_scope: "allow_always",
            },
            {
              id: "option-46",
              label: "Run this time",
              approval_scope: "allow_once",
            },
            {
              id: "option-11",
              label: "Skip execution",
              approval_scope: "deny_once",
            },
          ],
        },
      ],
    ),
  );
  const answer = vi.spyOn(client, "answer");
  noButton("Always permit");
  const decline = button("Skip execution");
  expect(decline.getAttribute("aria-keyshortcuts")).toBe("3");
  expect(button("Run this time").getAttribute("aria-keyshortcuts")).toBe("2");
  expect(button("More ways to allow")).toBeTruthy();
  decline.focus();
  fireEvent.keyDown(decline, { key: "3" });
  expect(answer.mock.calls).toEqual([
    ["c1", "req-1", { option_id: "option-11" }],
  ]);
  expect(
    await screen.findByLabelText("Tell Antigravity what to do instead"),
  ).toBeTruthy();
});

test("a persistent native denial stays in the provider's ordered choice list", async () => {
  const client = await open(
    one(
      {
        id: "c1",
        title: "Fixture Chat",
        activity: "waiting",
        harness: { id: "antigravity", name: "Antigravity" },
      },
      [
        {
          ...approval,
          title: "Antigravity wants to run",
          options: [
            {
              id: "option-14",
              label: "Never run",
              approval_scope: "deny_always",
            },
            {
              id: "option-65",
              label: "Run this time",
              approval_scope: "allow_once",
            },
          ],
        },
      ],
    ),
  );
  const answer = vi.spyOn(client, "answer");
  const request = within(
    screen.getByRole("group", { name: /^Antigravity wants to run/ }),
  );
  expect(request.getAllByRole("button")).toEqual([
    button("Never run"),
    button("Run this time"),
  ]);
  noButton("More ways to allow");
  const decline = button("Never run");
  decline.focus();
  fireEvent.keyDown(decline, { key: "1" });
  expect(answer.mock.calls).toEqual([
    ["c1", "req-1", { option_id: "option-14" }],
  ]);
  expect(
    await screen.findByLabelText("Tell Antigravity what to do instead"),
  ).toBeTruthy();
});

test("an approval with unknown scope keeps every choice in supplied order", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [
      {
        ...approval,
        options: [
          { id: "allow", label: "Allow always" },
          { id: "once", label: "Allow once" },
          { id: "deny", label: "Deny" },
        ],
      },
    ]),
  );
  const answer = vi.spyOn(client, "answer");
  const user = userEvent.setup();
  const choices = within(
    screen.getByRole("group", {
      name: "Codex wants to run npm install @pagerduty/pdjs",
    }),
  ).getAllByRole("button");
  expect(choices).toEqual([
    button("Allow always"),
    button("Allow once"),
    button("Deny"),
  ]);
  expect(
    choices.map((choice) => choice.getAttribute("aria-keyshortcuts")),
  ).toEqual(["1", "2", "3"]);
  button("Allow always").focus();
  await user.keyboard("2");
  expect(answer.mock.calls).toEqual([["c1", "req-1", { option_id: "once" }]]);
});

test("a typed denial between grants keeps approval choices in supplied row order", async () => {
  const [once, session, deny] = approval.options;
  await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [
      { ...approval, options: [once!, deny!, session!] },
    ]),
  );
  const choices = within(
    screen.getByRole("group", {
      name: "Codex wants to run npm install @pagerduty/pdjs",
    }),
  ).getAllByRole("button");
  expect(choices).toEqual([
    button("Allow once"),
    button("Deny"),
    button("Allow for this session"),
  ]);
  expect(
    choices.map((choice) => choice.getAttribute("aria-keyshortcuts")),
  ).toEqual(["1", "2", "3"]);
});

test("an approval preserves option focus order, numbered shortcuts, and retry", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [
      { ...approval, reason: "Allow installing the PagerDuty client?" },
    ]),
  );
  const request = screen.getByRole("group", {
    name: "Codex wants to run npm install @pagerduty/pdjs",
  });
  const footer = request.querySelector<HTMLElement>(
    '[data-slot="approval-footer"]',
  );
  expect(footer).not.toBeNull();
  const deny = within(footer!).getByRole("button", { name: "Deny" });
  const more = within(footer!).getByRole("button", {
    name: "More ways to allow",
  });
  const once = within(footer!).getByRole("button", { name: "Allow once" });

  expect(
    screen.queryByRole("menuitem", { name: "Allow for this session" }),
  ).toBeNull();
  expect(once.getAttribute("aria-keyshortcuts")).toBe("1");
  expect(deny.getAttribute("aria-keyshortcuts")).toBe("3");

  const user = userEvent.setup();
  deny.focus();
  for (const choice of [once, more]) {
    await user.tab();
    expect(document.activeElement).toBe(choice);
  }

  // ArrowUp from an empty composer still lands on the first Allow choice.
  const box = composer("Queue for Codex");
  box.focus();
  fireEvent.keyDown(box, { key: "ArrowUp" });
  expect(document.activeElement).toBe(once);
  fireEvent.keyDown(once, { key: "ArrowDown" });
  expect(document.activeElement).toBe(deny);
  fireEvent.keyDown(deny, { key: "ArrowDown" });
  expect(document.activeElement).toBe(box);
  let rejectAnswer!: (error: Error) => void;
  const answer = vi.spyOn(client, "answer").mockImplementationOnce(
    () =>
      new Promise<void>((_resolve, reject) => {
        rejectAnswer = reject;
      }),
  );
  box.focus();
  await user.keyboard("2");
  expect(answer).not.toHaveBeenCalled();
  more.focus();
  await user.keyboard("{ArrowDown}");
  const session = await screen.findByRole("menuitem", {
    name: "Allow for this session",
  });
  expect(session.getAttribute("aria-keyshortcuts")).toBe("2");
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(more));
  expect(screen.queryByRole("menu")).toBeNull();
  expect(answer).not.toHaveBeenCalled();

  // Pressing "2" submits the supplied wider grant with its menu closed.
  once.focus();
  fireEvent.keyDown(once, { key: "2" });
  expect(answer).toHaveBeenCalledWith("c1", "req-1", { option_id: "session" });
  expect(more.getAttribute("aria-busy")).toBe("true");
  expect(once.getAttribute("aria-disabled")).toBe("true");
  expect(document.activeElement).toBe(once);
  fireEvent.keyDown(once, { key: "1" });
  expect(answer).toHaveBeenCalledTimes(1);

  act(() => rejectAnswer(new Error("Disconnected")));
  expect(await within(request).findByText("Pick again to retry.")).toBeTruthy();

  // Pressing "3" denies and returns focus to the composer with post-Deny guidance.
  expect(document.activeElement).toBe(once);
  fireEvent.keyDown(once, { key: "3" });
  expect(answer).toHaveBeenLastCalledWith("c1", "req-1", { option_id: "deny" });
  const guidance = await screen.findByLabelText(
    "Tell Codex what to do instead",
  );
  await waitFor(() => expect(document.activeElement).toBe(guidance));
});

test("arrow keys visit both visible approval choices when Deny is supplied first", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [
      {
        ...approval,
        options: [
          { id: "deny", label: "Deny", approval_scope: "deny_once" },
          { id: "once", label: "Allow once", approval_scope: "allow_once" },
          {
            id: "session",
            label: "Allow for this session",
            approval_scope: "allow_for_session",
          },
        ],
      },
    ]),
  );
  const answer = vi.spyOn(client, "answer");
  const user = userEvent.setup();
  const box = composer("Queue for Codex");
  const once = button("Allow once");
  const deny = button("Deny");

  box.focus();
  await user.keyboard("{ArrowUp}");
  expect(document.activeElement).toBe(once);
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(deny);
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(box);
  await user.keyboard("{ArrowUp}{ArrowDown}{ArrowUp}");
  expect(document.activeElement).toBe(once);
  expect(screen.queryByRole("menu")).toBeNull();
  expect(once.getAttribute("aria-keyshortcuts")).toBe("2");
  expect(deny.getAttribute("aria-keyshortcuts")).toBe("1");
  expect(answer).not.toHaveBeenCalled();

  await user.keyboard("3");
  expect(answer.mock.calls).toEqual([
    ["c1", "req-1", { option_id: "session" }],
  ]);
  await waitFor(() => expect(document.activeElement).toBe(box));
});

test.each(["once", "session", "deny"] as const)(
  "an approval submitted by pointer returns the supplied %s option and restores focus",
  async (choice) => {
    const onlyOnce = choice === "once";
    const client = await open(
      one({ id: "c1", title: "Limiter", activity: "waiting" }, [
        {
          ...approval,
          options: onlyOnce
            ? approval.options.filter((option) => option.id !== "session")
            : approval.options,
        },
      ]),
    );
    const box = composer("Queue for Codex");
    const user = userEvent.setup();
    const answer = vi.spyOn(client, "answer");
    if (choice === "session") {
      openMenu("More ways to allow");
      await user.click(
        await screen.findByRole("menuitem", { name: "Allow for this session" }),
      );
    } else {
      if (onlyOnce) {
        expect(
          screen.queryByRole("button", { name: "More ways to allow" }),
        ).toBeNull();
      }
      await user.click(button(onlyOnce ? "Allow once" : "Deny"));
    }
    await waitFor(() =>
      expect(answer.mock.calls).toEqual([
        ["c1", "req-1", { option_id: choice }],
      ]),
    );
    await waitFor(() => expect(document.activeElement).toBe(box));
  },
);

test.each(["answered", "expired"] as const)(
  "a Deny reply waits for the host to mark the request %s before returning focus",
  async (state) => {
    const client = await open(
      one({ id: "c1", title: "Limiter", activity: "waiting" }, [approval]),
    );
    const answer = vi.spyOn(client, "answer").mockResolvedValueOnce(undefined);
    const deny = button("Deny");
    deny.focus();
    await act(async () => fireEvent.keyDown(deny, { key: "3" }));
    expect(answer).toHaveBeenCalledWith("c1", "req-1", { option_id: "deny" });
    expect(document.activeElement).toBe(deny);
    fireEvent.keyDown(deny, { key: "1" });
    expect(answer).toHaveBeenCalledTimes(1);

    act(() => client.push("c1", { ...approval, state }));
    const box = await screen.findByLabelText("Tell Codex what to do instead");
    expect(document.activeElement).toBe(box);
  },
);

test("multi-option Chat questions keep their vertical choice-row stack instead of an approval footer", async () => {
  await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [question]),
  );
  const request = screen.getByRole("group", {
    name: "What should the limiter do when Redis is unreachable?",
  });
  expect(request.querySelector('[data-slot="approval-footer"]')).toBeNull();
  expect(
    within(request).getByRole("button", {
      name: "Fail open",
      description: "Let logins through and log a warning",
    }),
  ).toBeTruthy();
  expect(
    within(request).getByRole("button", { name: "Fail closed" }),
  ).toBeTruthy();
});

test("an expired request cannot be answered", async () => {
  await open(
    one({ id: "c1", title: "Limiter" }, [{ ...approval, state: "expired" }]),
  );
  // What expired is set in mono, as step targets are (CH-30).
  const receipt = screen.getByText("npm install @pagerduty/pdjs");
  expect(receipt.tagName).toBe("CODE");
  expect(receipt.parentElement?.textContent).toBe(
    "Expired · npm install @pagerduty/pdjs",
  );
  expect(receipt.closest("button")).toBeNull();
  noButton("Allow once");
});

test("answering a request that expired behind a lost update is refused, then the view resyncs", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [approval]),
  );
  // The expiry never reaches this view.
  client.dropChanges("c1", 1);
  act(() => client.push("c1", { ...approval, state: "expired" }));
  const answer = vi.spyOn(client, "answer");
  const allow = button("Allow once");
  allow.focus();
  fireEvent.click(allow);
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Couldn't apply your answer. The request had already closed.",
  );
  expect(allow.getAttribute("aria-disabled")).toBeNull();
  expect(document.activeElement).toBe(allow);
  // The next change exposes the gap; the view takes a fresh snapshot.
  act(() => client.patch("c1", { activity: "idle" }));
  await waitFor(() =>
    expect(document.querySelector(".chat-receipt")?.textContent).toBe(
      "Expired · npm install @pagerduty/pdjs",
    ),
  );
  noButton("Allow once");
  expect(document.activeElement).not.toBe(composer("Message Codex"));
  expect(answer).toHaveBeenCalledTimes(1);
});

const question: TranscriptItem = {
  id: "q-1",
  at,
  kind: "request",
  request: "question",
  title: "Codex is asking you",
  subject: "What should the limiter do when Redis is unreachable?",
  options: [
    {
      id: "open",
      label: "Fail open",
      description: "Let logins through and log a warning",
    },
    { id: "closed", label: "Fail closed" },
  ],
  free_text: true,
  state: "pending",
};

test("a question takes an option by key inside the request, or a typed answer", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [question]),
  );
  const request = screen.getByRole("group", {
    name: "What should the limiter do when Redis is unreachable?",
  });
  const open_ = within(request).getByRole("button", { name: /Fail open/ });
  expect(open_.getAttribute("aria-keyshortcuts")).toBe("1");
  // ↑ from the empty message box reaches the first option; ↓ from the last
  // returns.
  const box = composer("Answer, or pick above");
  box.focus();
  fireEvent.keyDown(box, { key: "ArrowUp" });
  expect(document.activeElement).toBe(open_);
  const closed = within(request).getByRole("button", { name: "Fail closed" });
  closed.focus();
  fireEvent.keyDown(closed, { key: "ArrowDown" });
  expect(document.activeElement).toBe(box);

  type("Fail open for five minutes", "Answer, or pick above");
  fireEvent.click(button("Send"));
  expect(
    await screen.findByText("Answered · Fail open for five minutes"),
  ).toBeTruthy();
  const { items } = await client.openChat("c1");
  expect(items.filter((item) => item.kind === "user")).toEqual([]);
});

test.each(["pointer", "enter", "numbered choice"])(
  "answers Builder during a pending handoff by %s and leaves follow-ups queued",
  async (method) => {
    const handover = handoverSituation("queued", {
      to: {
        ...SITUATION_PARTIES.security,
        agent: SITUATION_PARTIES.reviewer.agent,
      },
    });
    const client = await open(
      one({ id: "c1", title: "Limiter", activity: "waiting", handover }, [
        { ...question, title: "Builder asks" },
      ]),
    );
    const answer = vi.spyOn(client, "answer");
    const queue = vi.spyOn(client, "queue");
    const send = vi.spyOn(client, "send");
    const sendHandover = vi.spyOn(client, "sendHandover");
    const user = userEvent.setup();
    const waiting = await screen.findByRole("region", {
      name: "Handoff to Reviewer",
    });
    const text = "Wait up to ten seconds";
    if (method === "numbered choice") {
      const choice = screen.getByRole("button", { name: /Fail open/ });
      choice.focus();
      await user.keyboard("2");
    } else {
      const box = composer("Answer, or pick above");
      fireEvent.change(box, { target: { value: text } });
      if (method === "pointer") await user.click(button("Send"));
      else {
        box.focus();
        await user.keyboard("{Enter}");
      }
    }
    expect(
      await screen.findByText(
        method === "numbered choice"
          ? "Answered · Fail closed"
          : `Answered · ${text}`,
        {},
        { timeout: 1500 },
      ),
    ).toBeTruthy();
    expect(answer).toHaveBeenCalledExactlyOnceWith(
      "c1",
      question.id,
      method === "numbered choice" ? { option_id: "closed" } : { text },
    );
    expect(waiting.isConnected).toBe(true);
    expect(queue).not.toHaveBeenCalled();
    expect(send).not.toHaveBeenCalled();
    expect(sendHandover).not.toHaveBeenCalled();
    expect((await client.openChat("c1")).chat.queue).toEqual([]);

    fireEvent.change(screen.getByRole("textbox"), {
      target: { value: "Check the retry afterward" },
    });
    await user.click(button("Queue"));
    expect(queue).toHaveBeenCalledTimes(1);
    expect((await client.openChat("c1")).chat.queue[0]?.text).toBe(
      "Check the retry afterward",
    );
  },
);

test("the message box leaves a question alone while another card shows", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [
      {
        id: "a-1",
        at,
        kind: "request",
        request: "approval",
        title: "Codex wants to run a command",
        options: [
          { id: "allow", label: "Allow once", approval_scope: "allow_once" },
        ],
        free_text: false,
        state: "pending",
      },
      question,
    ]),
  );
  const answer = vi.spyOn(client, "answer");
  expect(screen.queryByLabelText("Answer, or pick above")).toBeNull();
  fireEvent.click(button("Next request"));
  expect(await screen.findByLabelText("Answer, or pick above")).toBeTruthy();
  expect(answer).not.toHaveBeenCalled();
});

test.each([false, true])(
  "Chat navigation keeps text on its original answer or message route (typed before the question: %s)",
  async (beforeQuestion) => {
    const client = await open([
      ...one(
        {
          id: "c1",
          title: "Limiter",
          activity: beforeQuestion ? "idle" : "waiting",
        },
        beforeQuestion ? [] : [question],
      ),
      ...one({ id: "c2", title: "Other" }),
    ]);
    const answer = vi.spyOn(client, "answer");
    const send = vi.spyOn(client, "send");
    const text = "Keep these words";
    type(text, beforeQuestion ? "Message Codex" : "Answer, or pick above");
    if (beforeQuestion) {
      act(() => {
        client.push("c1", question);
        client.patch("c1", { activity: "waiting" });
      });
    }
    fireEvent.click(button(/^Other/));
    await screen.findByRole("heading", { name: "Other" });
    fireEvent.click(button(/^Limiter/));
    await screen.findByRole("heading", { name: "Limiter" });

    if (beforeQuestion) {
      expect(composer("Queue for Codex")).toHaveProperty("value", text);
      expect(screen.getByRole("textbox", { name: "Answer" })).toBeTruthy();
      steerNow();
      expect(send).toHaveBeenCalledWith("c1", text, []);
      expect(answer).not.toHaveBeenCalled();
    } else {
      expect(composer("Answer, or pick above")).toHaveProperty("value", text);
      fireEvent.click(button("Send"));
      expect(await screen.findByText(`Answered · ${text}`)).toBeTruthy();
      expect(answer).toHaveBeenCalledWith("c1", question.id, { text });
      expect(send).not.toHaveBeenCalled();
    }
  },
);

test.each(["composer", "dock"])(
  "composer and dock share one in-flight answer (started in %s)",
  async (from) => {
    const client = await open(
      one({ id: "c1", title: "Limiter", activity: "waiting" }, [question]),
    );
    const user = userEvent.setup();
    const answer = client.answer;
    const send = vi.spyOn(client, "send");
    let finish!: () => void;
    const pending = new Promise<void>((resolve) => {
      finish = resolve;
    });
    const submit = vi
      .spyOn(client, "answer")
      .mockImplementationOnce(async (...args) => {
        await pending;
        return answer(...args);
      });
    type("Fail open for five minutes", "Answer, or pick above");
    const choice = button("Fail closed");
    if (from === "dock") {
      choice.focus();
      await user.keyboard("{Enter}");
      expect(document.activeElement).toBe(choice);
    } else {
      fireEvent.click(button("Send"));
    }
    const box = composer("Answer, or pick above");
    expect(box).toHaveProperty("value", "Fail open for five minutes");
    expect(button("Send")).toHaveProperty("disabled", true);
    expect(choice.getAttribute("aria-disabled")).toBe("true");
    fireEvent.keyDown(box, { key: "Enter" });
    fireEvent.click(choice);
    choice.focus();
    await user.keyboard("{Enter} 2");
    expect(submit).toHaveBeenCalledTimes(1);
    expect(send).not.toHaveBeenCalled();
    await act(async () => finish());
    expect(
      await screen.findByText(
        from === "dock"
          ? "Answered · Fail closed"
          : "Answered · Fail open for five minutes",
      ),
    ).toBeTruthy();
  },
);

test("digits pick a question's option only while focus is inside the request", async () => {
  await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [question]),
  );
  fireEvent.keyDown(composer("Answer, or pick above"), { key: "2" });
  expect(
    screen.getByRole("group", { name: /Redis is unreachable/ }),
  ).toBeTruthy();
  fireEvent.keyDown(button(/Fail open/), { key: "2" });
  expect(await screen.findByText("Answered · Fail closed")).toBeTruthy();
});

test.each(["before", "after"])(
  "a native free-text question can be answered separately from a file attached %s it",
  async (when) => {
    const client = await open(
      one({ id: "c1", title: "Limiter", activity: "working" }),
    );
    const ask = () =>
      act(() => {
        client.push("c1", { ...question, options: [] });
        client.patch("c1", { activity: "waiting" });
      });
    if (when === "after") {
      ask();
      expect(composer("Answer, or pick above")).toBeTruthy();
    }
    const file = new File(["notes"], "notes.txt", { type: "text/plain" });
    fireEvent.change(screen.getByLabelText("Choose files to attach"), {
      target: { files: [file] },
    });
    if (when === "before") ask();
    type("Keep this caption", "Queue for Codex");
    const request = await screen.findByRole("group", {
      name: /Redis is unreachable/,
    });
    fireEvent.change(within(request).getByRole("textbox", { name: "Answer" }), {
      target: { value: "Fail open for five minutes" },
    });
    fireEvent.click(
      within(request).getByRole("button", { name: "Send answer" }),
    );
    expect(
      await screen.findByText("Answered · Fail open for five minutes"),
    ).toBeTruthy();
    expect(composer("Queue for Codex")).toHaveProperty(
      "value",
      "Keep this caption",
    );
    expect(screen.getByText("notes.txt")).toBeTruthy();
    expect(
      (await client.openChat("c1")).items.filter(
        (item) => item.kind === "user",
      ),
    ).toEqual([]);
  },
);

test("a quote stays on the message route while the dock holds the unsent answer", async () => {
  const id = "quoted-question";
  const client = await open(
    one({ id, title: "Limiter", activity: "waiting" }, [question]),
  );
  const send = vi.spyOn(client, "send").mockResolvedValue(undefined);
  const reply = vi.spyOn(client, "answer");
  type("Use the fallback", "Answer, or pick above");
  const record = { kind: "ticket", id: "t14" } as const;
  try {
    act(() =>
      addQuote(id, {
        source: "T-14 · Description",
        text: "Record both outcomes.",
        record,
      }),
    );
    expect(composer("Queue for Codex")).toHaveProperty("value", "");
    expect(screen.getByRole("textbox", { name: "Answer" })).toHaveProperty(
      "value",
      "Use the fallback",
    );
    type("Send this context", "Queue for Codex");
    fireEvent.keyDown(composer("Queue for Codex"), {
      key: "Enter",
      metaKey: true,
    });
    expect(send).toHaveBeenCalledWith(
      id,
      "> From T-14 · Description:\n> Record both outcomes.\n\nSend this context",
      [record],
    );
    expect(reply).not.toHaveBeenCalled();
  } finally {
    act(() => clearQuotes(id));
  }
});

test("an answer has a plain Enter action and no queue shortcut", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [question]),
  );
  const answer = vi.spyOn(client, "answer");
  const queue = vi.spyOn(client, "queue");
  const box = composer("Answer, or pick above");
  type("Answer this request", "Answer, or pick above");
  expect(button("Send").getAttribute("aria-description")).toBeNull();
  expect(button("Send").getAttribute("aria-keyshortcuts")).toBe("Enter");
  expect(fireEvent.keyDown(box, { key: "Enter", ctrlKey: true })).toBe(true);
  expect(fireEvent.keyDown(box, { key: "Enter", metaKey: true })).toBe(true);
  expect(answer).not.toHaveBeenCalled();
  expect(queue).not.toHaveBeenCalled();
  expect(box).toHaveProperty("value", "Answer this request");
  fireEvent.keyDown(box, { key: "Enter" });
  expect(
    await screen.findByText("Answered · Answer this request"),
  ).toBeTruthy();
  expect(answer).toHaveBeenCalledWith("c1", question.id, {
    text: "Answer this request",
  });
});

test("adding a file moves an unsent answer to its question and sends only the file", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [
      { ...question, options: [] },
    ]),
  );
  const send = vi.spyOn(client, "send").mockResolvedValue(undefined);
  const reply = vi.spyOn(client, "answer");
  type("Ask the operator", "Answer, or pick above");
  fireEvent.change(screen.getByLabelText("Choose files to attach"), {
    target: {
      files: [new File(["notes"], "notes.txt", { type: "text/plain" })],
    },
  });
  expect(screen.getByRole("textbox", { name: "Answer" })).toHaveProperty(
    "value",
    "Ask the operator",
  );
  const message = composer("Queue for Codex");
  expect(message).toHaveProperty("value", "");
  await waitFor(() =>
    expect(button("Queue")).toHaveProperty("disabled", false),
  );
  fireEvent.keyDown(message, { key: "Enter", metaKey: true });
  expect(send).toHaveBeenCalledWith(
    "c1",
    "",
    [],
    [{ name: "notes.txt", dataUrl: "data:text/plain;base64,bm90ZXM=" }],
  );
  expect(reply).not.toHaveBeenCalled();
  await waitFor(() =>
    expect(composer("Answer, or pick above")).toHaveProperty(
      "value",
      "Ask the operator",
    ),
  );
  fireEvent.click(button("Send"));
  expect(reply).toHaveBeenCalledWith("c1", question.id, {
    text: "Ask the operator",
  });
});

test("an ended question does not turn its unsent answer into a message", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [question]),
  );
  const send = vi.spyOn(client, "send");
  const reply = vi.spyOn(client, "answer");
  const box = composer("Answer, or pick above");
  box.focus();
  type("Earlier answer", "Answer, or pick above");
  act(() => {
    client.push("c1", { ...question, state: "expired" });
    client.patch("c1", { activity: "working" });
  });
  const message = composer("Queue for Codex");
  expect(message).toHaveProperty("value", "");
  expect(document.activeElement).toBe(message);
  fireEvent.keyDown(message, { key: "Enter" });
  expect(send).not.toHaveBeenCalled();
  expect(reply).not.toHaveBeenCalled();
  type("A separate message", "Queue for Codex");
  fireEvent.keyDown(message, { key: "Enter", metaKey: true });
  expect(send).toHaveBeenCalledWith("c1", "A separate message", []);
});

test("queue Edit keeps an unsent answer separate from the adopted message", async () => {
  const client = await open(
    one(
      {
        id: "c1",
        title: "Limiter",
        activity: "waiting",
        queue_paused: true,
        queue: [{ id: "q1", text: "Queued wording" }],
      },
      [{ ...question, options: [] }],
    ),
  );
  const send = vi.spyOn(client, "send");
  const reply = vi.spyOn(client, "answer");
  type("Earlier answer", "Answer, or pick above");
  fireEvent.click(button("Edit in the message box"));
  await waitFor(() =>
    expect(button("Queue")).toHaveProperty("disabled", false),
  );
  const message = composer("Queue for Codex");
  expect(message).toHaveProperty("value", "Queued wording");
  expect(screen.getByRole("textbox", { name: "Answer" })).toHaveProperty(
    "value",
    "Earlier answer",
  );
  expect(document.activeElement).toBe(message);
  fireEvent.keyDown(message, { key: "Enter", metaKey: true });
  expect(send).toHaveBeenCalledWith("c1", "Queued wording", [], undefined, {
    messageIds: ["q1"],
    commandId: expect.any(String),
  });
  expect(reply).not.toHaveBeenCalled();
});

test("an independent answer survives removing the last file and navigating during its submission", async () => {
  const client = await open([
    ...one({ id: "c1", title: "Limiter", activity: "waiting" }, [
      { ...question, options: [] },
    ]),
    ...one({ id: "c2", title: "Other" }),
  ]);
  const answer = () => screen.getByRole("textbox", { name: "Answer" });
  const navigateAwayAndBack = async () => {
    fireEvent.click(button(/^Other/));
    await screen.findByRole("heading", { name: "Other" });
    fireEvent.click(button(/^Limiter/));
    await screen.findByRole("heading", { name: "Limiter" });
    await screen.findByRole("textbox", { name: "Answer" });
  };
  fireEvent.change(screen.getByLabelText("Choose files to attach"), {
    target: {
      files: [new File(["notes"], "notes.txt", { type: "text/plain" })],
    },
  });
  fireEvent.change(answer(), {
    target: { value: "Fail open for five minutes" },
  });
  fireEvent.click(button("Remove notes.txt"));
  expect(composer("Queue for Codex")).toHaveProperty("value", "");
  expect(answer()).toHaveProperty("value", "Fail open for five minutes");
  type("Independent message", "Queue for Codex");
  await navigateAwayAndBack();
  expect(answer()).toHaveProperty("value", "Fail open for five minutes");

  const sendAnswer = client.answer;
  let finish!: () => void;
  const pending = new Promise<void>((resolve) => {
    finish = resolve;
  });
  const save = vi
    .spyOn(client, "answer")
    .mockImplementationOnce(async (...args) => {
      await pending;
      return sendAnswer(...args);
    });
  fireEvent.click(button("Send answer"));
  await navigateAwayAndBack();
  expect(answer()).toHaveProperty("readOnly", true);
  expect(answer()).toHaveProperty("value", "Fail open for five minutes");
  expect(button("Send answer")).toHaveProperty("disabled", true);
  fireEvent.submit(answer().closest("form")!);
  expect(save).toHaveBeenCalledTimes(1);

  await act(async () => finish());
  expect(
    await screen.findByText("Answered · Fail open for five minutes"),
  ).toBeTruthy();
  await waitFor(() =>
    expect(screen.queryByRole("textbox", { name: "Answer" })).toBeNull(),
  );
  expect(composer("Queue for Codex")).toHaveProperty(
    "value",
    "Independent message",
  );
});

test("an expired independent question keeps the message draft and forgets the old answer", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [
      { ...question, options: [] },
    ]),
  );
  const answer = () => screen.getByRole("textbox", { name: "Answer" });
  fireEvent.change(screen.getByLabelText("Choose files to attach"), {
    target: {
      files: [new File(["notes"], "notes.txt", { type: "text/plain" })],
    },
  });
  fireEvent.change(answer(), { target: { value: "Old answer" } });
  type("Keep this message", "Queue for Codex");
  fireEvent.click(button("Remove notes.txt"));
  let fail!: (reason: Error) => void;
  vi.spyOn(client, "answer").mockReturnValueOnce(
    new Promise<void>((_, reject) => {
      fail = reject;
    }),
  );
  fireEvent.click(button("Send answer"));
  act(() => client.push("c1", { ...question, options: [], state: "expired" }));
  await waitFor(() =>
    expect(screen.queryByRole("textbox", { name: "Answer" })).toBeNull(),
  );
  await act(async () => fail(new Error("Closed while submitting")));
  act(() => client.push("c1", { ...question, id: "next", options: [] }));
  expect(await screen.findByRole("textbox", { name: "Answer" })).toHaveProperty(
    "value",
    "",
  );
  expect(composer("Queue for Codex")).toHaveProperty(
    "value",
    "Keep this message",
  );
});

test("a request arriving mid-draft takes no focus, and the draft keeps its meaning", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "working" }),
  );
  composer("Queue for Codex").focus();
  type("use Redis", "Queue for Codex");
  act(() => {
    client.push("c1", question);
    client.patch("c1", { activity: "waiting" });
  });
  await screen.findByRole("group", { name: /Redis is unreachable/ });
  expect(composer("Queue for Codex")).toHaveProperty("value", "use Redis");
  // A request never takes focus from the message box.
  expect(document.activeElement).toBe(composer("Queue for Codex"));
  expect(button("Queue")).toBeTruthy();
  // Emptied, the box answers the question.
  type("", "Queue for Codex");
  expect(composer("Answer, or pick above")).toBeTruthy();
});

test.each(["before", "after"])(
  "a file-only draft attached %s a question stays a message",
  async (when) => {
    const client = await open(
      one({ id: "c1", title: "Limiter", activity: "working" }),
    );
    const ask = () =>
      act(() => {
        client.push("c1", question);
        client.patch("c1", { activity: "waiting" });
      });
    if (when === "after") ask();
    const file = new File(["notes"], "question.txt", { type: "text/plain" });
    fireEvent.change(screen.getByLabelText("Choose files to attach"), {
      target: { files: [file] },
    });
    if (when === "before") ask();
    expect(composer("Queue for Codex")).toHaveProperty("value", "");
    expect(
      screen.getByRole("group", { name: /Redis is unreachable/ }),
    ).toBeTruthy();
    await waitFor(() =>
      expect(button("Queue")).toHaveProperty("disabled", false),
    );
    const send = vi.spyOn(client, "send");
    const answer = vi.spyOn(client, "answer");
    steerNow();
    expect(send).toHaveBeenCalledWith(
      "c1",
      "",
      [],
      [{ name: "question.txt", dataUrl: "data:text/plain;base64,bm90ZXM=" }],
    );
    expect(answer).not.toHaveBeenCalled();
  },
);

test("an uncertain delivery is never resent unless the person says so", async () => {
  const client = await open(
    one(
      {
        id: "c1",
        title: "Limiter",
        activity: "interrupted",
        problem: { kind: "uncertain_delivery", message_id: "u1" },
      },
      [
        {
          id: "u1",
          at,
          kind: "user",
          text: "Ship it",
          delivery: "uncertain",
        },
      ],
    ),
  );
  expect(
    within(screen.getByRole("list", { name: "Chats" })).getByText(
      "Not confirmed",
    ),
  ).toBeTruthy();
  expect(screen.getByText("Did Codex get your message?")).toBeTruthy();
  type("hello?");
  expect(button("Send")).toHaveProperty("disabled", true);
  fireEvent.click(button("Don't send"));
  expect(await screen.findByText("Not confirmed · set aside")).toBeTruthy();
  const { items, chat } = await client.openChat("c1");
  expect(items).toHaveLength(1);
  expect(chat.activity).toBe("idle");
});

test("failures say exactly what stopped the Chat and how to recover", async () => {
  const client = await open(
    one(
      {
        id: "c1",
        title: "Limiter",
        activity: "failed",
        problem: {
          kind: "usage_limit",
          past: true,
          resets_at: new Date(2026, 10, 12, 15, 0).getTime() / 1000,
        },
        queue: [{ id: "q1", text: "then add tests" }],
      },
      [reply("r1", "Half way there.")],
    ),
  );
  const notice = screen.getByRole("alert");
  expect(
    notice.querySelector('[data-slot="status-dot"][data-tone="attention"]'),
  ).not.toBeNull();
  expect(notice.textContent).toContain("Codex reached your usage limit");
  expect(notice.querySelector(".chat-request-age")?.textContent).toBe(
    "Resets on Nov 12 at 3:00 PM",
  );
  expect(notice.textContent).toContain(
    "It resets on Nov 12 at 3:00 PM. The last turn stopped there; your work so far is kept.",
  );
  // It is why the last turn stopped: the person can still send.
  type("try again");
  expect(button("Send")).toHaveProperty("disabled", false);
  type("");
  // Output and queued input are retained; nothing is sent for the person.
  expect(screen.getAllByText("Half way there.").length).toBeGreaterThan(0);
  expect(screen.getByText("then add tests")).toBeTruthy();
  // Seen once opened, the row says the outcome in words without the dot.
  expect(
    within(screen.getByRole("list", { name: "Chats" })).getByRole("button", {
      name: /^Limiter/,
    }).textContent,
  ).toContain("Usage limit reached");

  act(() =>
    client.patch("c1", {
      problem: {
        kind: "sandbox_unavailable",
        message: "helper_unknown_error: setup refresh had errors",
        help_url: "https://example.com/sandbox",
      },
    }),
  );
  const sandbox = await screen.findByText("Codex can't run commands here");
  const sandboxAlert = sandbox.closest("[data-tone]");
  expect(sandboxAlert?.getAttribute("data-tone")).toBe("error");
  expect(
    sandboxAlert?.querySelector(
      '[data-slot="status-dot"][data-tone="attention"]',
    ),
  ).not.toBeNull();
  // #387 M18: the harness's message ends as a sentence before ticketd's.
  expect(sandboxAlert?.textContent).toContain(
    "setup refresh had errors. ticketd won't lower its permissions",
  );
  expect(button(/Sandbox help/)).toBeTruthy();

  act(() =>
    client.patch("c1", {
      problem: { kind: "failed", message: "The process exited with code 1." },
    }),
  );
  expect(
    (await screen.findByText("Codex stopped with an error")).closest(
      '[data-slot="alert"]',
    )?.textContent,
  ).toContain(
    "The process exited with code 1. What it finished before that is kept; the turn is not complete.",
  );
  fireEvent.click(button("Check again"));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});

test.each(["Checkout", "Choose a folder…"])(
  "a missing folder keeps the Chat readable and can be replaced via %s",
  async (choice) => {
    const client = await open(
      one(
        {
          id: "c1",
          title: "Reset email",
          activity: "failed",
          folder: {
            missing: true,
            path: "~/ticketd/chats/reset-email",
            name: "reset-email",
          },
          problem: {
            kind: "folder_missing",
            path: "~/ticketd/chats/reset-email",
          },
        },
        [reply("r1", "Drafted the copy.")],
      ),
    );
    expect(screen.getAllByText("Drafted the copy.").length).toBeGreaterThan(0);
    expect(screen.queryByLabelText("Message Codex")).toBeNull();
    // Missing folder shows in Details > Context with Missing metadata.
    fireEvent.click(button(/^Details/));
    const details = await screen.findByRole("complementary", {
      name: "Chat details",
    });
    expect(
      within(details).getByRole("button", {
        name: "reset-email, Missing, copy path",
      }),
    ).toBeTruthy();
    // The path reads like the folder popover's: one line, not a code block.
    const notice = screen.getByRole("alert");
    expect(notice.querySelector('[data-slot="path-text"]')?.textContent).toBe(
      "~/ticketd/chats/reset-email",
    );
    expect(notice.querySelector("code")).toBeNull();
    expect(notice.textContent).toContain("wasn't found. Nothing was re-run.");
    const path = "/work/emails";
    if (choice === "Checkout") {
      client.projectCheckouts = [
        {
          project: { id: "missing", title: "Missing checkout" },
          path: "~/ticketd/chats/reset-email",
        },
        { project: { id: "p1", title: "Checkout" }, path },
      ];
    }
    client.nextFolder = path;
    const browse = vi.spyOn(client, "pickFolder");
    fireEvent.keyDown(button("Choose a folder…"), { key: "Enter" });
    const replacement = await screen.findByRole("menuitem", {
      name: choice === "Checkout" ? "Checkout /work/emails" : choice,
    });
    expect(
      screen.queryByRole("menuitem", { name: /Missing checkout/ }),
    ).toBeNull();
    fireEvent.click(replacement);
    expect(browse).toHaveBeenCalledTimes(choice === "Checkout" ? 0 : 1);
    expect(await screen.findByLabelText("Message Codex")).toBeTruthy();
    expect(
      within(details).getByRole("button", {
        name: "emails, Local, copy path",
      }),
    ).toBeTruthy();
  },
);

const nativeHistoryLost = {
  id: "c1",
  title: "Limiter",
  harness: { id: "antigravity", name: "Antigravity" },
  activity: "failed",
  problem: { kind: "history_lost", history_recovery: "start_fresh" },
} as const;

test("starting a native-only Chat fresh focuses its composer when it opens without importing past messages", async () => {
  const user = userEvent.setup();
  const client = await open(
    one(nativeHistoryLost, [reply("r1", "Added the limiter.")]),
  );
  const notice = screen.getByRole("alert");
  expect(notice.textContent).toContain("without importing earlier messages");
  expect(screen.queryByLabelText("Message Antigravity")).toBeNull();
  noButton("Resume in a fresh session…");
  const publishFreshSession = client.resume.bind(client);
  let confirmResume!: () => void;
  const pendingResume = new Promise<void>((resolve) => {
    confirmResume = resolve;
  });
  const resume = vi.spyOn(client, "resume").mockReturnValueOnce(pendingResume);
  const start = within(notice).getByRole("button", { name: "Start fresh" });
  act(() => start.focus());
  await user.keyboard("{Enter}");
  expect(resume).toHaveBeenCalledWith("c1", { kind: "none" });

  await act(async () => confirmResume());
  expect(document.activeElement).toBe(start);
  expect(screen.queryByLabelText("Message Antigravity")).toBeNull();

  await act(() => publishFreshSession("c1", { kind: "none" }));
  const message = await screen.findByLabelText("Message Antigravity");
  expect(document.activeElement).toBe(message);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(conversation().getByText("Added the limiter.")).toBeTruthy();
  expect(
    screen.getByText("Fresh session · no earlier messages imported"),
  ).toBeTruthy();
  expect(
    (await client.openChat("c1")).items.some((item) => item.kind === "user"),
  ).toBe(false);
});

test("a fresh session preserves focus moved elsewhere while recovery is pending", async () => {
  const user = userEvent.setup();
  const client = await open(
    one({
      ...nativeHistoryLost,
      activity: "idle",
      problem: null,
      queue_paused: true,
      queue: [{ id: "q1", text: "Add a regression test." }],
    }),
  );
  fireEvent.click(button("Edit in the message box"));
  await waitFor(() =>
    expect(composer("Message Antigravity")).toHaveProperty(
      "value",
      "Add a regression test.",
    ),
  );
  act(() =>
    client.patch("c1", {
      activity: nativeHistoryLost.activity,
      problem: nativeHistoryLost.problem,
    }),
  );

  const publishFreshSession = client.resume.bind(client);
  let confirmResume!: () => void;
  const pendingResume = new Promise<void>((resolve) => {
    confirmResume = resolve;
  });
  vi.spyOn(client, "resume").mockReturnValueOnce(pendingResume);
  act(() => button("Start fresh").focus());
  await user.keyboard("{Enter}");
  const other = button("Chat actions");
  act(() => other.focus());

  await act(() => publishFreshSession("c1", { kind: "none" }));
  expect(composer("Message Antigravity")).toHaveProperty(
    "value",
    "Add a regression test.",
  );
  expect(document.activeElement).toBe(other);
  await act(async () => confirmResume());
  expect(document.activeElement).toBe(other);
});

test("a failed fresh session keeps the recovery action focused and shows the failure", async () => {
  const user = userEvent.setup();
  const client = await open(one(nativeHistoryLost));
  vi.spyOn(client, "resume").mockRejectedValueOnce(
    new Error("Session refused"),
  );
  const start = button("Start fresh");
  act(() => start.focus());
  await user.keyboard("{Enter}");

  const failure = await screen.findByText("Couldn't start a fresh session.");
  expect(failure.closest('[role="alert"]')).toBeTruthy();
  expect(document.activeElement).toBe(start);
  expect(screen.queryByLabelText("Message Antigravity")).toBeNull();
});

test.each([
  { id: "codex", name: "Codex" },
  { id: "claude-code", name: "Claude Code" },
])(
  "$name resumes the same Chat in a fresh session with chosen history",
  async (harness) => {
    const client = await open(
      one(
        {
          id: "c1",
          title: "Limiter",
          harness,
          activity: "failed",
          problem: { kind: "history_lost", history_recovery: "select_history" },
        },
        [
          {
            id: "u1",
            at,
            kind: "user",
            text: "Add a limiter",
            delivery: "delivered",
          },
          reply("r1", "Added the limiter."),
        ],
      ),
    );
    expect(screen.queryByLabelText(`Message ${harness.name}`)).toBeNull();
    fireEvent.click(button("Resume in a fresh session…"));
    const dialog = await screen.findByRole("dialog", {
      name: "Resume in a fresh session",
    });
    expect(
      within(dialog).getByText(/Selected history includes message text only/),
    ).toBeTruthy();
    const choices = within(dialog).getByRole("radiogroup", {
      name: "History to give the new session",
    });
    expect(
      within(choices).getByRole("radio", { name: /The last response/ }),
    ).toHaveProperty("checked", true);
    expect(within(choices).getByText("2 messages in this Chat")).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: "Resume" }));
    expect(
      await screen.findByText("Fresh session · started with the last response"),
    ).toBeTruthy();
    expect(
      await screen.findByLabelText(`Message ${harness.name}`),
    ).toBeTruthy();
    // Nothing was sent on the person's behalf.
    const { items } = await client.openChat("c1");
    expect(items.filter((item) => item.kind === "user")).toHaveLength(1);
  },
);

test("picking messages turns the transcript into the history picker", async () => {
  await open(
    one(
      {
        id: "c1",
        title: "Limiter",
        activity: "failed",
        problem: { kind: "history_lost", history_recovery: "select_history" },
      },
      [
        {
          id: "u1",
          at,
          kind: "user",
          text: "Add a limiter",
          delivery: "delivered",
        },
        {
          id: "u2",
          at,
          kind: "user",
          text: "",
          delivery: "delivered",
          attachments: [
            { id: "file1", name: "notes.txt", media_type: "text/plain" },
          ],
        },
        reply("r1", "Added the limiter."),
      ],
    ),
  );
  fireEvent.click(button("Resume in a fresh session…"));
  const dialog = await screen.findByRole("dialog");
  expect(
    within(dialog).getByText(/Attachment-only messages are skipped/),
  ).toBeTruthy();
  fireEvent.click(
    within(dialog).getByRole("radio", { name: "Let me pick messages…" }),
  );
  fireEvent.click(within(dialog).getByRole("button", { name: "Resume" }));
  expect(
    await screen.findByText(
      "Pick the messages to give the new session · 0 of 2. Only message text is included.",
    ),
  ).toBeTruthy();
  expect(button("Save notes.txt")).toBeTruthy();
  expect(screen.getAllByRole("checkbox")).toHaveLength(2);
  expect(button("Resume")).toHaveProperty("disabled", true);
  fireEvent.click(
    screen.getByRole("checkbox", {
      name: "Include the reply: Added the limiter.",
    }),
  );
  expect(
    screen.getByText(/Pick the messages to give the new session · 1 of 2/),
  ).toBeTruthy();
  fireEvent.click(button("Resume"));
  expect(
    await screen.findByText("Fresh session · started with 1 picked message"),
  ).toBeTruthy();
});

test("Escape cancels picking messages and returns focus to recovery", async () => {
  const user = userEvent.setup();
  const client = await open(
    one({ id: "c1", title: "Limiter" }, [
      youSaid,
      reply("r1", "Added the limiter."),
    ]),
  );
  const resume = vi.spyOn(client, "resume");
  type("Keep this draft");
  act(() =>
    client.patch("c1", {
      activity: "failed",
      problem: { kind: "history_lost", history_recovery: "select_history" },
    }),
  );
  const recovery = await screen.findByRole("button", {
    name: "Resume in a fresh session…",
  });
  await user.click(recovery);
  const dialog = await screen.findByRole("dialog");
  await user.click(
    within(dialog).getByRole("radio", { name: "Let me pick messages…" }),
  );
  await user.click(within(dialog).getByRole("button", { name: "Resume" }));
  const messages = await screen.findAllByRole("checkbox", {
    name: /^Include /,
  });
  await waitFor(() => expect(document.activeElement).toBe(button("Cancel")));
  await user.click(messages[0]!);
  await user.click(messages[1]!);
  expect(screen.getByText(/Pick the messages.*2 of 2/)).toBeTruthy();
  act(() => messages[1]!.focus());
  await user.keyboard("{Escape}");

  expect(screen.queryAllByRole("checkbox", { name: /^Include / })).toHaveLength(
    0,
  );
  expect(document.activeElement).toBe(button("Resume in a fresh session…"));
  expect(resume).not.toHaveBeenCalled();
  act(() => client.patch("c1", { activity: "idle", problem: null }));
  expect(composer()).toHaveProperty("value", "Keep this draft");
});

test("a pending picked-history resume keeps the selection until the host replies", async () => {
  const user = userEvent.setup();
  const client = await open(
    one(
      {
        id: "c1",
        title: "Limiter",
        activity: "failed",
        problem: { kind: "history_lost", history_recovery: "select_history" },
      },
      [youSaid, reply("r1", "Added the limiter.")],
    ),
  );
  const pending = deferred<void>();
  const resume = vi
    .spyOn(client, "resume")
    .mockReturnValueOnce(pending.promise);
  await user.click(button("Resume in a fresh session…"));
  const dialog = within(await screen.findByRole("dialog"));
  await user.click(
    dialog.getByRole("radio", { name: "Let me pick messages…" }),
  );
  await user.click(dialog.getByRole("button", { name: "Resume" }));
  const included = await screen.findByRole("checkbox", {
    name: /Include the reply/,
  });
  const other = screen.getByRole("checkbox", { name: /Include your message/ });
  await user.click(included);
  const submit = button("Resume");
  act(() => submit.focus());
  await user.keyboard("{Enter}{Escape}");

  expect(included.isConnected).toBe(true);
  expect(document.activeElement).toBe(submit);
  expect(submit).toBe(button("Resuming…"));
  expect(submit.getAttribute("aria-disabled")).toBe("true");
  expect(button("Cancel")).toHaveProperty("disabled", true);
  expect(other).toHaveProperty("disabled", true);
  await user.keyboard("{Enter}");
  fireEvent.click(submit);
  await user.click(button("Cancel"));
  await user.click(other);
  expect(resume).toHaveBeenCalledExactlyOnceWith("c1", {
    kind: "picked",
    ids: ["r1"],
  });
  expect(other).toHaveProperty("checked", false);
  expect(included).toHaveProperty("checked", true);

  await act(async () =>
    pending.reject(new ChatError("failed", "Session refused")),
  );
  expect(
    screen.getByText("Couldn't resume the Chat.").closest('[role="alert"]'),
  ).toBeTruthy();
  expect(included).toHaveProperty("checked", true);
  expect(other).toHaveProperty("disabled", false);
  expect(button("Cancel")).toHaveProperty("disabled", false);
  await user.click(other);
  act(() => button("Resume").focus());
  await user.keyboard("{Enter}");
  expect(resume).toHaveBeenNthCalledWith(2, "c1", {
    kind: "picked",
    ids: expect.arrayContaining(["r1", "u1"]),
  });
  expect(
    await screen.findByText("Fresh session · started with 2 picked messages"),
  ).toBeTruthy();
  expect(document.activeElement).toBe(composer());
});

test.each(["Chat actions", "Actions for Limiter"])(
  "renames the open Chat from %s while the agent works",
  async (opener) => {
    const client = await open(
      one({ id: "kept", title: "Limiter", activity: "working" }),
    );
    openMenu(opener);
    fireEvent.click(await screen.findByRole("menuitem", { name: "Rename…" }));

    const dialog = within(
      await screen.findByRole("dialog", { name: "Rename Chat" }),
    );
    const field = dialog.getByRole("textbox", { name: "Chat title" });
    const save = dialog.getByRole("button", { name: "Save name" });
    expect(field).toHaveProperty("value", "Limiter");
    fireEvent.change(field, { target: { value: "   " } });
    expect(save).toHaveProperty("disabled", true);
    fireEvent.change(field, { target: { value: "First\u2028Second" } });
    expect(save).toHaveProperty("disabled", true);
    expect(
      dialog.getByRole("textbox", {
        name: "Chat title",
        description: "Use a single line for the Chat title.",
      }),
    ).toBe(field);
    fireEvent.change(field, { target: { value: " Sign-in rate limiter " } });
    expect(field.getAttribute("aria-describedby")).toBeNull();
    fireEvent.click(save);

    expect(
      await screen.findByRole("heading", { name: "Sign-in rate limiter" }),
    ).toBeTruthy();
    expect(
      await screen.findByRole("button", {
        name: /Sign-in rate limiter.*Working/,
      }),
    ).toBeTruthy();
    expect((await client.openChat("kept")).chat).toMatchObject({
      title: "Sign-in rate limiter",
      activity: "working",
    });
  },
);

test("saving the displayed Chat title still sends a rename", async () => {
  const client = await open(one({ id: "kept", title: "Limiter" }));
  const rename = vi.spyOn(client, "rename");
  openMenu("Chat actions");
  fireEvent.click(await screen.findByRole("menuitem", { name: "Rename…" }));

  const dialog = await screen.findByRole("dialog", { name: "Rename Chat" });
  fireEvent.click(within(dialog).getByRole("button", { name: "Save name" }));

  await waitFor(() => expect(rename).toHaveBeenCalledWith("kept", "Limiter"));
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Rename Chat" })).toBeNull(),
  );
});

test("archive keeps the work running; trash stops it and restore re-runs nothing", async () => {
  const client = await open(
    one({ id: "kept", title: "Limiter", activity: "working" }),
  );
  openMenu("Chat actions");
  fireEvent.click(await screen.findByRole("menuitem", { name: "Archive" }));
  expect(await screen.findByRole("button", { name: "Unarchive" })).toBeTruthy();
  expect(await screen.findByText("No Chats yet")).toBeTruthy();
  expect(button("Stop")).toBeTruthy();
  expect((await client.openChat("kept")).chat.activity).toBe("working");

  openMenu("Chats");
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: "Archived Chats" }),
  );
  expect(
    await screen.findByRole("heading", { name: "Archived Chats" }),
  ).toBeTruthy();
  fireEvent.click(await screen.findByRole("button", { name: /^Limiter/ }));
  await screen.findByRole("button", { name: "Unarchive" });

  openMenu("Chat actions");
  const trashItem = await screen.findByRole("menuitem", {
    name: "Move to Trash",
  });
  const menu = trashItem.closest('[role="menu"]') as HTMLElement;
  for (const row of within(menu).getAllByRole("menuitem")) {
    expect(row.firstElementChild?.tagName.toLowerCase(), row.textContent).toBe(
      "svg",
    );
    expect(row.firstElementChild?.getAttribute("aria-hidden")).toBe("true");
  }
  expect(trashItem.getAttribute("data-variant")).toBe("destructive");
  fireEvent.click(trashItem);
  expect(
    await screen.findByText(/^In Trash\. History, queued messages/),
  ).toBeTruthy();
  expect(screen.queryByLabelText("Message Codex")).toBeNull();
  expect(screen.queryByRole("group", { name: "Linked records" })).toBeNull();
  fireEvent.click(button("Restore"));
  expect(await screen.findByLabelText("Message Codex")).toBeTruthy();
  const { chat, items } = await client.openChat("kept");
  expect(chat).toMatchObject({ retention: "active", activity: "interrupted" });
  expect(items.filter((item) => item.kind === "user")).toEqual([]);
});

test("the list says which Chats need the person, in words as well as the dot", async () => {
  await open([
    {
      chat: chatState({
        id: "c1",
        title: "Alert on-call",
        activity: "waiting",
        links: [
          {
            kind: "ticket",
            id: "t13",
            reference: "T-13",
            title: "Page on-call",
            status: "In progress",
          },
        ],
      }),
      items: [approval],
    },
    { chat: chatState({ id: "c2", title: "Limiter", activity: "working" }) },
  ]);
  const rows = within(screen.getByRole("list", { name: "Chats" }));
  const waiting = rows.getByRole("button", { name: /^Alert on-call/ });
  expect(waiting.textContent).toContain(
    "Approval needed\u00a0· npm install @pagerduty/pdjs",
  );
  // One context item: the first ticket, not the folder (#368).
  expect(waiting.textContent).toContain("T-13");
  expect(waiting.textContent).not.toContain("web-app");
  expect(waiting.getAttribute("aria-current")).toBe("true");
  // Read in order: title, harness, status, context.
  expect(waiting.textContent?.startsWith("Alert on-call, Codex,")).toBe(true);
  expect(waiting.getAttribute("aria-current")).toBe("true");
  expect(waiting.hasAttribute("data-attention")).toBe(true);
  const working = rows.getByRole("button", { name: /^Limiter/ });
  expect(working.textContent).toContain("Working");
  expect(working.hasAttribute("data-attention")).toBe(false);
});

test("working Chat rows show their specific action and keep the working status accessible", async () => {
  await open([
    {
      chat: chatState({
        id: "checking",
        title: "Checkout",
        activity: "working",
      }),
      items: [
        {
          id: "turn",
          kind: "turn",
          turn_id: "turn",
          at,
          started_at: at,
          outcome: "active",
        },
        {
          id: "steps",
          kind: "steps",
          turn_id: "turn",
          at,
          steps: [
            {
              kind: "run",
              target: "npm test",
              command: "npm test",
              description: "Testing checkout",
              state: "running",
            },
          ],
        },
      ],
    },
    {
      chat: chatState({
        id: "starting",
        title: "Shipping",
        activity: "working",
      }),
    },
  ]);
  const rows = within(screen.getByRole("list", { name: "Chats" }));
  const checking = rows.getByRole("button", {
    name: /^Checkout.*Working.*Testing checkout/,
  });
  expect(
    within(checking).getByText("Testing checkout", { exact: true }),
  ).toBeTruthy();
  expect(
    within(rows.getByRole("button", { name: /^Shipping.*Working/ })).getByText(
      "Working",
      { exact: true },
    ),
  ).toBeTruthy();
});

const demoTicket = {
  kind: "ticket" as const,
  id: "t12",
  reference: "T-12",
  title: "Design the attachment review",
  status: "In progress",
};

test("the Chat header keeps the linked ticket reference compact and exposes its Project status", async () => {
  await open(
    one({
      id: "c1",
      title: "Limiter",
      links: [
        {
          ...demoTicket,
          project_status: {
            id: "status",
            name: "Ready to verify",
            color: "purple",
          },
        },
        { ...demoTicket, id: "t15", reference: "T-15" },
      ],
    }),
  );
  const chip = button("Open T-12 Design the attachment review");
  expect(chip.textContent).toBe("T-12+1");
  const user = userEvent.setup();
  await user.hover(chip);
  expect((await screen.findByRole("tooltip")).textContent).toContain(
    "Design the attachment review · Ready to verify · 1 more in Details",
  );
  expect(screen.queryByRole("group", { name: "Linked records" })).toBeNull();
});

test("a Chat row identifies the linked ticket's named status", async () => {
  await open(
    one({
      id: "c1",
      title: "Limiter",
      links: [
        {
          ...demoTicket,
          project_status: { id: "fixing", name: "Fixing", color: "teal" },
        },
      ],
    }),
  );
  const list = screen.getByRole("list", { name: "Chats" });
  const row = within(list).getByRole("button", { name: /^Limiter/ });
  expect(within(row).getByRole("img", { name: "Fixing" }).dataset.color).toBe(
    "teal",
  );
});

test("the header says the full title in a tooltip only while the title is cut", async () => {
  const title = "A title long enough that the header has to cut it short";
  await open(one({ id: "c1", title }));
  const heading = screen.getByRole("heading", { name: title });
  const measure = (cut: boolean) => {
    Object.defineProperty(heading, "scrollWidth", {
      configurable: true,
      value: cut ? 400 : 100,
    });
    Object.defineProperty(heading, "clientWidth", {
      configurable: true,
      value: 200,
    });
    Object.defineProperty(heading, "scrollHeight", {
      configurable: true,
      value: 20,
    });
    Object.defineProperty(heading, "clientHeight", {
      configurable: true,
      value: 20,
    });
  };
  measure(false);
  await userEvent.hover(heading);
  expect(await screen.queryByRole("tooltip")).toBeNull();
  await userEvent.unhover(heading);
  measure(true);
  await userEvent.hover(heading);
  const tip = await screen.findByRole("tooltip");
  expect(tip.textContent).toBe(title);
});

test.each(["right-click", "Shift+F10"])(
  "%s on a Chat row opens its shared actions without switching Chats",
  async (how) => {
    await open([
      { chat: chatState({ id: "c1", title: "Alert on-call" }) },
      {
        chat: chatState({ id: "c2", title: "Limiter", unseen: true }),
        items: [reply("r1", "All **done**")],
      },
    ]);
    const rows = within(screen.getByRole("list", { name: "Chats" }));
    const alert = rows.getByRole("button", { name: /^Alert on-call/ });
    const before = rows.queryAllByRole("button", { current: "true" }).length;
    const limiter = rows.getByRole("button", { name: /^Limiter/ });
    if (how === "right-click") fireEvent.contextMenu(limiter);
    else {
      limiter.focus();
      fireEvent.keyDown(limiter, { key: "F10", shiftKey: true });
    }
    const menu = await screen.findByRole("menu", {
      name: "Actions for Limiter",
    });
    expect(
      within(menu)
        .getAllByRole("menuitem")
        .map((item) => item.textContent),
    ).toEqual([
      "Open↵",
      "Mark as read",
      "Mute notifications",
      "Pin Chat",
      "Rename…",
      "Link a record…",
      "Archive",
      "Move to Trash",
    ]);
    expect(limiter.getAttribute("data-ctx-target")).toBe("row");
    expect(rows.queryAllByRole("button", { current: "true" }).length).toBe(
      before,
    );
    expect(alert).toBeTruthy();
  },
);

test("a row's actions mark it unread or read and mute it, and say a refusal", async () => {
  const client = await open([
    { chat: chatState({ id: "c1", title: "Alert on-call" }) },
    {
      chat: chatState({ id: "c2", title: "Limiter", unseen: true }),
      items: [reply("r1", "All **done**")],
    },
  ]);
  const rows = within(screen.getByRole("list", { name: "Chats" }));
  const done = rows.getByRole("button", { name: /^Limiter/ });
  expect(done.textContent).toContain("Done\u00a0· All done");
  expect(done.textContent).toContain("unread");

  openMenu("Actions for Limiter");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Mark as read" }),
  );
  await waitFor(() =>
    expect(
      rows.getByRole("button", { name: /^Limiter/ }).textContent,
    ).not.toContain("unread"),
  );
  // Seen, the row says its last line in words.
  expect(rows.getByRole("button", { name: /^Limiter/ }).textContent).toContain(
    "All done",
  );

  openMenu("Actions for Limiter");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Mute notifications" }),
  );
  await waitFor(() =>
    expect(
      rows.getByRole("button", { name: /^Limiter/ }).textContent,
    ).toContain("muted"),
  );
  openMenu("Actions for Limiter");
  expect(
    await screen.findByRole("menuitem", { name: "Unmute notifications" }),
  ).toBeTruthy();
  fireEvent.keyDown(document.activeElement ?? document.body, {
    key: "Escape",
  });

  client.markUnread = async () => {
    throw new Error("The workspace is read-only.");
  };
  openMenu("Actions for Limiter");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Mark as unread" }),
  );
  await revealFailureDetails();
  expect(await screen.findByText("The workspace is read-only.")).toBeTruthy();
});

test("a clicked notification focuses the request title and accepts its numbered answer", async () => {
  const user = userEvent.setup();
  const client = await open([
    ...one({ id: "c1", title: "Limiter", activity: "waiting" }, [approval]),
    ...one({ id: "c2", title: "Other" }),
  ]);
  fireEvent.click(await screen.findByRole("button", { name: /^Other/ }));
  act(() => client.requestOpen({ chat_id: "c1", retention: "active" }));
  const title = await screen.findByRole("heading", { name: /wants to run/ });
  await waitFor(() => expect(document.activeElement).toBe(title));
  await user.keyboard("2");
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "Allow once" })).toBeNull(),
  );
  expect((await client.openChat("c1")).items).toContainEqual(
    expect.objectContaining({
      id: "req-1",
      state: "answered",
      outcome: 'You chose "Allow for this session"',
    }),
  );
});

test("a clicked notification opens its Chat under its own list", async () => {
  const client = await open([]);
  await act(async () => {
    await client.createChat({
      command_id: "x",
      harness_id: "codex",
      folder: null,
      links: [],
      message: "Rate-limit failed logins",
    });
  });
  await client.archive("chat-1");
  act(() => client.requestOpen({ chat_id: "chat-1", retention: "archived" }));
  expect(
    await screen.findByRole("heading", { name: "Rate-limit failed logins" }),
  ).toBe(document.activeElement);
  expect(screen.getByRole("heading", { name: "Archived Chats" })).toBeTruthy();
});

test("a view that missed changes resyncs from a snapshot instead of showing a broken transcript", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "working" }, [
      { id: "r1", at, kind: "response", text: "Reading", state: "streaming" },
    ]),
  );
  client.dropChanges("c1", 2);
  act(() => {
    client.streamText("c1", "r1", " the spec,");
    client.streamText("c1", "r1", " then the tests,");
    client.streamText("c1", "r1", " then writing.");
  });
  // Each streamed chunk is a span of its own, so read the whole reply.
  await waitFor(() =>
    expect(document.querySelector(".chat-ai")?.textContent).toContain(
      "Reading the spec, then the tests, then writing.",
    ),
  );
});

test("a reconnect keeps the first prompt of a Chat that opened empty", async () => {
  const client = await open(one({ id: "c1", title: "Empty Chat" }));
  const message = (id: string, text: string): TranscriptItem => ({
    id,
    at,
    kind: "user",
    text,
    delivery: "delivered",
  });
  act(() => client.push("c1", message("first", "The original prompt")));
  expect(conversation().getByText("The original prompt")).toBeTruthy();

  act(() => {
    for (let index = 0; index < 200; index += 1) {
      client.push("c1", message(`later-${index}`, `Later message ${index}`));
    }
    client.dropChanges("c1", 1);
    client.push("c1", message("missed", "An update missed by the feed"));
    client.push("c1", message("latest", "The latest message"));
  });

  expect(await conversation().findByText("The latest message")).toBeTruthy();
  expect(conversation().getByText("The original prompt")).toBeTruthy();
  expect(conversation().getByText("An update missed by the feed")).toBeTruthy();
});

test("typing into a Chat draft leaves the loaded transcript alone", async () => {
  const renderTranscript = vi.spyOn(transcript.Transcript, "type");
  const client = await open(
    one({ id: "c1", title: "Long Chat" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:01Z"),
      inTurn({
        id: "history-steps",
        at,
        kind: "steps",
        steps: Array.from({ length: 100 }, () => ({
          kind: "run" as const,
          target: "npm test",
        })),
      }),
      inTurn(reply("history-reply", "The tests passed.")),
    ]),
  );
  expect(await conversation().findByText("The tests passed.")).toBeTruthy();
  const box = composer() as HTMLTextAreaElement;
  box.focus();
  const reopen = vi.spyOn(client, "openChat");
  const send = vi.spyOn(client, "send");
  expect(renderTranscript).toHaveBeenCalled();
  renderTranscript.mockClear();

  await userEvent.setup().keyboard("Read the next report.");

  expect(box.value).toBe("Read the next report.");
  expect(document.activeElement).toBe(box);
  expect(reopen).not.toHaveBeenCalled();
  expect(send).not.toHaveBeenCalled();
  expect(renderTranscript.mock.calls).toHaveLength(0);
});

test("a delayed send and a reconnect keep the composer on the current draft", async () => {
  const client = await open(
    one({
      id: "c1",
      title: "Reconnect Chat",
      steering: { available: true, effect: "Joins after the current step" },
    }),
  );
  const acknowledged = deferred<void>();
  const send = client.send;
  const submit = vi
    .spyOn(client, "send")
    .mockImplementationOnce(async (...args) => {
      await acknowledged.promise;
      return send(...args);
    });
  const box = composer() as HTMLTextAreaElement;
  box.focus();
  const user = userEvent.setup();
  await user.keyboard("Start the report{Enter}");

  expect(submit).toHaveBeenCalledExactlyOnceWith("c1", "Start the report", []);
  expect(box.value).toBe("Start the report");
  expect(document.activeElement).toBe(box);
  await act(async () => acknowledged.resolve());
  expect(await conversation().findByText("Start the report")).toBeTruthy();
  expect(box.value).toBe("");

  act(() => {
    client.push("c1", {
      id: "r1",
      at,
      kind: "response",
      text: "Report",
      state: "streaming",
    });
  });
  await user.keyboard("Include");
  act(() => {
    client.streamText("c1", "r1", " is");
    client.dropChanges("c1", 1);
    client.streamText("c1", "r1", " already");
    client.streamText("c1", "r1", " running.");
  });
  await waitFor(() => {
    expect(conversation().getByText(/Report/).textContent).toBe(
      "Report is already running.",
    );
  });
  expect(box.value).toBe("Include");
  expect(document.activeElement).toBe(box);
  await user.keyboard(" the totals too");

  steerNow();

  expect(
    await conversation().findByText("Include the totals too"),
  ).toBeTruthy();
  expect(submit).toHaveBeenCalledTimes(2);
  expect(submit).toHaveBeenLastCalledWith("c1", "Include the totals too", []);
  expect(box.value).toBe("");
  expect(document.activeElement).toBe(box);
});

// The full history and 20 streaming batches can take over two minutes on a busy runner.
test("a large transcript keeps up with many small streamed updates", async () => {
  const approachTop = observeEarlierHistory();
  const history: TranscriptItem[] = Array.from({ length: 300 }, (_, index) =>
    index % 2
      ? reply(`r${index}`, `Reply ${index}`)
      : {
          id: `u${index}`,
          at,
          kind: "user",
          text: `Message ${index}`,
          delivery: "delivered",
        },
  );
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "working" }, [
      ...history,
      { id: "live", at, kind: "response", text: "", state: "streaming" },
    ]),
  );
  expect(approachTop()).toBe(1);
  expect(await conversation().findByText("Message 0")).toBeTruthy();
  // Deltas arrive in separate ticks, as coalesced host updates do.
  for (let batch = 0; batch < 20; batch += 1)
    act(() => {
      for (let part = 0; part < 25; part += 1)
        client.streamText("c1", "live", `${batch * 25 + part} `);
    });
  const expected = Array.from({ length: 500 }, (_, index) => index).join(" ");
  await waitFor(() =>
    expect(
      [...document.querySelectorAll(".chat-ai")].some((reply) =>
        reply.textContent?.endsWith(expected),
      ),
    ).toBe(true),
  );
  expect(screen.getByText("Reply 299")).toBeTruthy();
}, 180_000);

const inTurn = (item: TranscriptItem): TranscriptItem => ({
  ...item,
  turn_id: "t1",
});
const turnTiming = (
  outcome: Extract<TranscriptItem, { kind: "turn" }>["outcome"],
  ended?: string,
): TranscriptItem => ({
  id: "turn:t1",
  at,
  kind: "turn",
  turn_id: "t1",
  started_at: at,
  ...(ended && { ended_at: ended }),
  outcome,
});
const youSaid: TranscriptItem = {
  id: "u1",
  at,
  kind: "user",
  text: "Rate-limit failed logins",
  delivery: "delivered",
  turn_id: "t1",
};

test("Antigravity's native quota diagnostic is shown once with both failure statuses", async () => {
  const diagnostic =
    "\n⚠ agent executor error: generating and executing: Error 429, Message: Synthetic fixture quota exhausted for this test., Status: RESOURCE_EXHAUSTED, Details: []\n";
  const client = await open(
    one(
      {
        id: "c1",
        title: "Native quota failure",
        harness: { id: "antigravity", name: "Antigravity" },
        activity: "failed",
        problem: {
          kind: "usage_limit",
          past: true,
          message: diagnostic,
          resets_at: null,
        },
      },
      [
        { ...youSaid, text: "QA566_QUOTA_FINAL_STATUS" },
        turnTiming("failed", "2026-11-10T10:00:01Z"),
        inTurn(reply("r1", diagnostic)),
        inTurn({
          id: "t1",
          at: "2026-11-10T10:00:01Z",
          kind: "marker",
          reason: "failed",
          message: diagnostic,
        }),
      ],
    ),
  );

  const notice = await screen.findByRole("alert");
  const pane = notice.closest(".chat-body");
  expect(pane?.textContent?.split(diagnostic.trim())).toHaveLength(2);
  expect(conversation().getByText(diagnostic.trim())).toBeTruthy();
  expect(
    conversation().getByText(
      "Stopped at your usage limit. Edits already made are kept.",
    ),
  ).toBeTruthy();
  expect(notice.textContent).toContain("Antigravity reached your usage limit");
  expect(notice.textContent).toContain("It didn't say when it resets.");

  act(() => client.patch("c1", { activity: "idle", problem: null }));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(pane?.textContent?.split(diagnostic.trim())).toHaveLength(2);
});

test("a quota refusal keeps the draft and lets a saved Chat recheck", async () => {
  const client = await open(one({ id: "c1", title: "Quota refusal" }));
  const checkAgain = vi
    .spyOn(client, "checkAgain")
    .mockResolvedValue(undefined);
  const send = vi.spyOn(client, "send").mockImplementationOnce(async () => {
    client.patch("c1", {
      problem: {
        kind: "usage_limit",
        past: true,
        message: "The account refused the message",
      },
    });
    throw new ChatError("failed", "The account refused the message");
  });
  type("Keep this message ready to send.");
  fireEvent.keyDown(composer(), { key: "Enter" });
  await waitFor(() => expect(send).toHaveBeenCalledOnce());
  const recheck = await screen.findByRole("button", { name: "Check again" });
  expect((composer() as HTMLTextAreaElement).value).toBe(
    "Keep this message ready to send.",
  );
  fireEvent.click(recheck);
  await waitFor(() => expect(checkAgain).toHaveBeenCalledWith("c1"));
  expect((composer() as HTMLTextAreaElement).value).toBe(
    "Keep this message ready to send.",
  );
});

test.each([
  { id: "antigravity", name: "Antigravity" },
  { id: "codex", name: "Codex" },
])(
  "$name keeps distinct assistant text, turn failure detail and usage-limit detail",
  async (harness) => {
    await open(
      one(
        {
          id: "c1",
          title: "Quota failure with partial work",
          harness,
          activity: "failed",
          problem: {
            kind: "usage_limit",
            past: true,
            message: "The account's usage limit was reached",
          },
        },
        [
          youSaid,
          turnTiming("failed", "2026-11-10T10:00:01Z"),
          inTurn(reply("r1", "I finished the draft.")),
          inTurn({
            id: "t1",
            at: "2026-11-10T10:00:01Z",
            kind: "marker",
            reason: "failed",
            message: "The harness could not run the final check",
          }),
        ],
      ),
    );

    expect(conversation().getByText("I finished the draft.")).toBeTruthy();
    expect(
      conversation().getByText(
        /This turn failed\. The harness could not run the final check/,
      ),
    ).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toContain(
      "The account's usage limit was reached.",
    );
  },
);

test("a model of another Harness switches the next message to it, and one of the Chat's own takes that back", async () => {
  await open(
    one(
      { id: "c1", title: "Retries", harness: { id: "codex", name: "Codex" } },
      [youSaid],
    ),
  );
  const pickModel = async (current: RegExp, harness: string, model: RegExp) => {
    fireEvent.click(await screen.findByRole("button", { name: current }));
    fireEvent.click(await screen.findByRole("tab", { name: harness }));
    fireEvent.click((await screen.findAllByRole("radio", { name: model }))[0]!);
  };

  await pickModel(/^Codex/, "Claude Code", /^Sonnet 5/);
  expect(
    await screen.findByText(/^Switches to Claude Code with this message/),
  ).toBeTruthy();

  await pickModel(/^Claude Code, model Sonnet 5/, "Codex", /.+/);
  await waitFor(() =>
    expect(screen.queryByText(/^Switches to Claude Code/)).toBeNull(),
  );
});

test("Switch Harness on the usage limit card labels and focuses the destination draft", async () => {
  await open(
    one(
      {
        id: "c1",
        title: "Retries",
        harness: { id: "codex", name: "Codex" },
        activity: "failed",
        problem: { kind: "usage_limit", past: true },
      },
      [youSaid],
    ),
  );
  await screen.findByRole("button", { name: "Switch Harness" });
  openMenu("Switch Harness");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /^Claude Code/ }),
  );
  await waitFor(() =>
    expect(document.activeElement).toBe(screen.getByRole("textbox")),
  );
  const box = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "Message Claude Code",
  });
  expect(box.placeholder).toBe("Message Claude Code");
  expect(box.value).toBe("Continue from where you stopped.");
  expect(screen.queryByRole("alert")).toBeNull();

  fireEvent.click(button("Stay with Codex"));
  expect(document.activeElement).toBe(
    screen.getByRole("textbox", { name: "Message Codex" }),
  );
  expect(box.placeholder).toBe("Message Codex");
});

test("the interrupted Turn card offers a switch and prepares a continuation draft", async () => {
  await open(
    one(
      {
        id: "c1",
        title: "Retries",
        harness: { id: "codex", name: "Codex" },
        activity: "interrupted",
        problem: {
          kind: "failed",
          title: "Turn interrupted",
          message: "Work already saved is kept.",
          past: true,
        },
      },
      [youSaid],
    ),
  );
  const card = await screen.findByRole("alert");
  expect(
    card.querySelector('[data-slot="alert-description"]')?.textContent,
  ).toBe("Work already saved is kept.");
  await within(card).findByRole("button", { name: "Check again" });
  await within(card).findByRole("button", { name: "Switch Harness" });
  openMenu("Switch Harness");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /^Claude Code/ }),
  );
  const box = await screen.findByRole<HTMLTextAreaElement>("textbox", {
    name: "Message Claude Code",
  });
  await waitFor(() => expect(document.activeElement).toBe(box));
  expect(box.value).toBe("Continue from where you stopped.");
});

test("Switch Harness from Chat actions labels the keyboard-selected destination until canceled", async () => {
  await open(
    one(
      {
        id: "c1",
        title: "Retries",
        harness: { id: "claude-code", name: "Claude Code" },
      },
      [youSaid],
    ),
  );
  const user = userEvent.setup();
  openMenu("Chat actions");
  const switchHarness = await screen.findByRole("menuitem", {
    name: "Switch Harness",
  });
  act(() => switchHarness.focus());
  await user.keyboard("{ArrowRight}");
  const codex = await screen.findByRole("menuitem", { name: /^Codex/ });
  expect(document.activeElement).toBe(codex);
  await user.keyboard("{Enter}");

  await waitFor(() =>
    expect(document.activeElement).toBe(screen.getByRole("textbox")),
  );
  const box = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "Message Codex",
  });
  expect(box.placeholder).toBe("Message Codex");

  await user.click(button("Stay with Claude Code"));
  expect(document.activeElement).toBe(
    screen.getByRole("textbox", { name: "Message Claude Code" }),
  );
  expect(box.placeholder).toBe("Message Claude Code");
});

test("usage limit waiting card lets you opt in to continue once, hides Continue when missing or past, and collapses to Cancel line", async () => {
  const fixedNow = new Date(2026, 11, 25, 18, 0).getTime();
  const sameDay = new Date(2026, 11, 25, 19, 31).getTime() / 1000;
  const nextDay = new Date(2026, 11, 26, 10, 15).getTime() / 1000;
  const past = new Date(2026, 11, 25, 17, 0).getTime() / 1000;
  const sameClock = new Date(sameDay * 1000).toLocaleTimeString(undefined, {
    hour: "numeric",
    minute: "2-digit",
  });
  const nextDayStr = new Date(nextDay * 1000).toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
  });
  const nextClock = new Date(nextDay * 1000).toLocaleTimeString(undefined, {
    hour: "numeric",
    minute: "2-digit",
  });
  const dateSpy = vi.spyOn(Date, "now").mockReturnValue(fixedNow);
  try {
    const client = await open(
      one(
        {
          id: "c-limit",
          title: "Rate limit chat",
          harness: { id: "codex", name: "Codex" },
          activity: "failed",
          problem: {
            kind: "usage_limit",
            past: true,
            resets_at: sameDay,
          },
        },
        [youSaid],
      ),
    );
    const schedule = vi.spyOn(client, "scheduleContinue");
    const cancel = vi.spyOn(client, "cancelContinue");

    const card = await screen.findByRole("alert");
    expect(card.textContent).toContain("Codex reached your usage limit");
    expect(card.textContent).toContain(`Resets at ${sameClock}`);
    // Fact appears once on the card, in WaitingCardHead's right-aligned time slot.
    expect(card.querySelector(".chat-request-age")?.textContent).toBe(
      `Resets at ${sameClock}`,
    );
    expect(
      card.querySelector('[data-slot="alert-description"]')?.textContent,
    ).not.toContain("Resets ");
    expect(card.textContent?.split(`Resets at ${sameClock}`)).toHaveLength(2);
    await within(card).findByRole("button", { name: "Switch Harness" });
    const buttons = within(card).getAllByRole("button");
    expect(buttons.map((b) => b.textContent)).toEqual([
      "Switch Harness",
      "Check again",
      `Continue at ${sameClock}`,
    ]);

    fireEvent.click(buttons[2]!);
    await waitFor(() =>
      expect(schedule).toHaveBeenCalledWith(
        "c-limit",
        new Date(sameDay * 1000).toISOString(),
      ),
    );
    const scheduledText = await screen.findByText(
      (_, node) =>
        node?.tagName === "SPAN" &&
        node.textContent ===
          `Continues at ${sameClock}. If ticketd is closed then, it continues when ticketd next starts.`,
    );
    const scheduled = scheduledText.closest('[role="status"]') as HTMLElement;
    expect(scheduled).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();

    fireEvent.click(within(scheduled).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(cancel).toHaveBeenCalledWith("c-limit"));
    expect(await screen.findByRole("alert")).toBeTruthy();

    // Another day includes the date on the button.
    act(() =>
      client.patch("c-limit", {
        problem: { kind: "usage_limit", past: true, resets_at: nextDay },
      }),
    );
    expect(
      await screen.findByRole("button", {
        name: `Continue on ${nextDayStr} at ${nextClock}`,
      }),
    ).toBeTruthy();

    // Past or missing reset time shows only Check again.
    act(() =>
      client.patch("c-limit", {
        problem: { kind: "usage_limit", past: true, resets_at: past },
      }),
    );
    expect(screen.queryByRole("button", { name: /^Continue/ })).toBeNull();
    expect(screen.getByRole("button", { name: "Check again" })).toBeTruthy();

    act(() =>
      client.patch("c-limit", {
        problem: { kind: "usage_limit", past: true, resets_at: null },
      }),
    );
    expect(screen.queryByRole("button", { name: /^Continue/ })).toBeNull();
    expect(screen.getByRole("button", { name: "Check again" })).toBeTruthy();
  } finally {
    dateSpy.mockRestore();
  }
});

const failedRun: Step = {
  kind: "run",
  target: "npm run test:all",
  command: "npm run test:all",
  folder: "apps/desktop",
  state: "failed",
  exit_code: 1,
  output: "FAIL limiter.test.ts",
  truncated: { kept_bytes: 1_048_576, total_bytes: 3_565_158 },
};

const readFile = (id: string): TranscriptItem =>
  inTurn({
    id,
    at,
    kind: "steps",
    steps: [
      {
        kind: "read",
        target: "src/auth/limiter.ts",
        targets: [{ text: "src/auth/limiter.ts" }],
      },
    ],
  });

test("a folded turn keeps its background task's Step row, with the badge, under the work line", async () => {
  const task = {
    id: "bt-1",
    native_id: "native-bt-1",
    kind: "monitor" as const,
    state: "running" as const,
    title: "Watch the limiter log",
    tool_id: "bg1",
    started_at: at,
    stoppable: false,
    output_available: true,
    output_source: "rpc" as const,
  };
  await open(
    one({ id: "c-bg", title: "Limiter", background_tasks: [task] }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:02:13Z"),
      readFile("s1"),
      inTurn({
        id: "bg1",
        at,
        kind: "steps",
        steps: [
          {
            kind: "run",
            target: "tail -f logs/limiter.log",
            command: "tail -f logs/limiter.log",
            state: "done",
          },
        ],
      }),
      inTurn(reply("r1", "The limiter is in.")),
    ]),
  );
  // The work is folded: the plain read is out of sight, the task's row is not.
  expect(screen.queryByText(/src\/auth\/limiter\.ts/)).toBeNull();
  const badge = button(/^Background task, monitoring/);
  const row = badge.closest(".chat-steps")!;
  expect(row.textContent).toContain("tail -f logs/limiter.log");
  // A monitor wears the Activity icon, not the terminal's.
  expect(row.querySelector(".lucide-activity")).toBeTruthy();
  expect(row.querySelector(".lucide-terminal")).toBeNull();
});

test("a turn whose only work started background tasks keeps its work line, with the Step visible beneath it", async () => {
  const task = {
    id: "bt-1",
    native_id: "native-bt-1",
    kind: "command" as const,
    state: "completed" as const,
    title: "Run the tests",
    tool_id: "bg1",
    started_at: at,
    ended_at: at,
    elapsed_ms: 50_000,
    stoppable: false,
    output_available: true,
    output_source: "rpc" as const,
  };
  await open(
    one({ id: "c-bg2", title: "Limiter", background_tasks: [task] }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:02:13Z"),
      inTurn({
        id: "bg1",
        at,
        kind: "steps",
        steps: [
          {
            kind: "run",
            target: "npm test",
            command: "npm test",
            state: "done",
          },
        ],
      }),
      inTurn(reply("r1", "Started.")),
    ]),
  );
  const summary = button("Ran 1 command");
  expect(summary.getAttribute("aria-expanded")).toBe("false");
  // Finished background tasks fold inside the turn summary line (T-UB956).
  expect(
    screen.queryByRole("button", { name: /^Background task, completed/ }),
  ).toBeNull();
  // Opened, the Step still shows as itself, not behind a "Ran 1 command" row.
  fireEvent.click(summary);
  expect(button(/^Background task, completed/)).toBeTruthy();
  const work = screen.getByRole("group", { name: "Ran 1 command" });
  expect(
    within(work).queryByRole("button", { name: /^Ran 1 command/ }),
  ).toBeNull();
});

test("a finished turn with only an answer reads straight through to the reply actions and time", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date(2026, 10, 20, 12));
  await open(
    one({ id: "c-quiet", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:02:13Z"),
      inTurn(reply("r1", "The limiter is in.")),
    ]),
  );
  // An answer without Steps reads directly after the message.
  noButton(/Worked/);
  const time = document.querySelector<HTMLElement>(".chat-turn-time")!;
  expect(time.textContent).toMatch(/^Nov\s+10$/);
  const answer = conversation().getByText("The limiter is in.");
  expect(
    answer.compareDocumentPosition(time) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  fireEvent.pointerMove(time);
  expect((await screen.findByRole("tooltip")).textContent).toMatch(
    /^Started Nov 10(, 2026)?, .+ · Ended .+$/,
  );
});

test("a finished turn shows its start once, on the work line, with the exact times in its tooltip", async () => {
  // Only the date is fixed, so the day label does not depend on when the suite runs.
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date(2026, 10, 20, 12));
  await open(
    one({ id: "c1", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:02:13Z"),
      readFile("s1"),
      stepItem("test", npmTest),
      inTurn(reply("r1", "The limiter is in.")),
    ]),
  );
  const time = document.querySelector<HTMLElement>(".chat-turn-time")!;
  expect(time.textContent).toMatch(/^Nov\s+10$/);
  // The time is not part of the fold button's name: that stays the work line's words.
  expect(button("Read 1 file and ran 1 command").textContent).not.toMatch(
    /Nov/,
  );
  fireEvent.pointerMove(time);
  expect((await screen.findByRole("tooltip")).textContent).toMatch(
    /^Started Nov 10(, 2026)?, .+ · Ended .+$/,
  );
  // Your message has no time under it; Copy stays.
  expect(document.querySelector(".chat-you-part .chat-fine")).toBeNull();
  expect(
    within(document.querySelector<HTMLElement>(".chat-you-part")!).getByRole(
      "button",
      { name: "Copy message" },
    ),
  ).toBeTruthy();
});

test("Copy and Save as Document belong to a turn's final response, not its progress notes", async () => {
  await open(
    one({ id: "c1", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:02:13Z"),
      inTurn(reply("r1", "Reading the limiter first.")),
      readFile("s1"),
      inTurn(reply("r2", "The limiter is in.")),
    ]),
  );
  const names = ["Copy response", "Save as Document"];
  const count = () =>
    names.map((name) => screen.queryAllByRole("button", { name }).length);
  expect(count()).toEqual([1, 1]);
  expect(button("Read 1 file").getAttribute("aria-description")).toContain(
    "Codex · Worked for 2m 13s · 1 step",
  );
  expect(document.querySelector(".chat-reply-author")).toBeNull();
  // Opening the work shows the progress note, and it still has no actions.
  fireEvent.click(button("Read 1 file"));
  expect(conversation().getByText("Reading the limiter first.")).toBeTruthy();
  expect(count()).toEqual([1, 1]);
  // The actions sit at the end of the turn, below everything it shows.
  const copy = button("Copy response");
  const unit = copy.closest(".chat-turn-unit")!;
  expect(unit.lastElementChild?.contains(copy)).toBe(true);
});

test("right-clicking a response offers Copy response, Save as Document and Add to chat; Add to chat has no key without a selection", async () => {
  await open(
    one({ id: "c1", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:02:13Z"),
      inTurn(reply("r2", "The limiter is in.")),
    ]),
  );
  clearQuotes("c1");
  const response = document.querySelector<HTMLElement>(".chat-ai")!;
  expect(response.dataset.chatSource).toBe("Chat response");
  fireEvent.contextMenu(response);
  const menu = screen.getByRole("menu", { name: "Response actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent?.trim()),
  ).toEqual(["Copy response", "Save as Document", "Add to chat"]);
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Add to chat" }));
  expect(quoteDraft("c1").map((quote) => quote.text)).toEqual([
    "The limiter is in.",
  ]);
  clearQuotes("c1");
});

test("right-clicking a selection in a response opens the selection menu, not the response menu", async () => {
  await open(
    one({ id: "c1", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:02:13Z"),
      inTurn(reply("r2", "The limiter is in.")),
    ]),
  );
  const response = document.querySelector<HTMLElement>(".chat-ai")!;
  const range = document.createRange();
  range.selectNodeContents(response.querySelector("p")!);
  document.getSelection()?.removeAllRanges();
  document.getSelection()?.addRange(range);
  fireEvent.contextMenu(response.querySelector("p")!);
  const menu = await screen.findByRole("menu", { name: "Selection actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent?.trim()),
  ).toEqual([
    expect.stringMatching(/^Copy/),
    "Copy as Markdown quote",
    expect.stringMatching(/^Add to chat/),
    "Create ticket from selection…",
  ]);
  expect(screen.queryByRole("menu", { name: "Response actions" })).toBeNull();
});

test("right-clicking a code block leads with Copy code", async () => {
  await open(
    one({ id: "c1", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:02:13Z"),
      inTurn(reply("r2", "Run:\n\n```sh\nnpm test\n```")),
    ]),
  );
  fireEvent.contextMenu(document.querySelector(".markdown-code-block pre")!);
  const menu = screen.getByRole("menu", { name: "Response actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent?.trim()),
  ).toEqual(["Copy code", "Copy response", "Save as Document", "Add to chat"]);
});

test("a turn still running offers no reply actions", async () => {
  await open(
    one({ id: "c1", title: "Limiter", activity: "working" }, [
      youSaid,
      turnTiming("active"),
      inTurn(reply("r1", "Reading the limiter first.")),
      readFile("s1"),
    ]),
  );
  // A running turn's text arrives in chunks, so it is read as a whole.
  await waitFor(() =>
    expect(document.querySelector(".chat-col")?.textContent).toContain(
      "Reading the limiter first.",
    ),
  );
  noButton("Copy response");
  noButton("Save as Document");
});

test("a finished turn folds under one row, its final response outside, and opens to each step's output", async () => {
  await open(
    one({ id: "finished-fold", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:02:13Z"),
      inTurn({
        id: "s1",
        at,
        kind: "steps",
        steps: [
          {
            kind: "edit",
            target: "src/auth/limiter.ts",
            targets: [{ text: "src/auth/limiter.ts" }],
          },
          failedRun,
        ],
      }),
      inTurn(reply("r1", "The limiter is in.")),
    ]),
  );
  const row = button("Edited 1 file and ran 1 command · 1 failed");
  expect(row.getAttribute("aria-expanded")).toBe("false");
  // Result first: the answer is outside the fold, the work inside it.
  expect(conversation().getByText("The limiter is in.")).toBeTruthy();
  expect(screen.queryByText("src/auth/limiter.ts")).toBeNull();
  fireEvent.click(row);
  expect(row.getAttribute("aria-expanded")).toBe("true");
  const body = screen.getByRole("group", {
    name: "Edited 1 file and ran 1 command · 1 failed",
  });
  expect(row.getAttribute("aria-controls")).toBe(body.id);
  expect(document.querySelector(".chat-stretch-row")).toBeNull();
  // A row with nothing to open is not a control; its file name is.
  expect(
    within(body)
      .getByRole("button", { name: "Open src/auth/limiter.ts" })
      .closest(".chat-steps")?.tagName,
  ).toBe("DIV");
  const line = button("Run npm run test:all, Failed");
  fireEvent.click(line);
  expect(line.getAttribute("aria-expanded")).toBe("true");
  const output = screen.getByRole("region", {
    name: "Output of npm run test:all",
  });
  expect(output.textContent).toBe("$ npm run test:all\n\nFAIL limiter.test.ts");
  expect(output.tabIndex).toBe(0);
  expect(screen.getByText("Exit 1 · in apps/desktop")).toBeTruthy();
  expect(
    screen.getByText(
      "Truncated: ticketd keeps the last 1 MiB of 3.4 MiB. Codex saw all of it.",
    ),
  ).toBeTruthy();
  // Your toggle wins: closing hides the work again.
  fireEvent.click(row);
  expect(
    screen.queryByRole("group", { name: /Edited 1 file and ran 1 command/ }),
  ).toBeNull();
});

test("a stopped turn folds too, with its stop marker below the response", async () => {
  await open(
    one({ id: "stopped-fold", title: "Migrate" }, [
      youSaid,
      turnTiming("stopped", "2026-11-10T10:00:40Z"),
      inTurn({
        id: "s1",
        at,
        kind: "steps",
        steps: [{ ...failedRun, state: "running" }],
      }),
      { id: "t1", at, kind: "marker", reason: "stopped", turn_id: "t1" },
    ]),
    "Migrate",
  );
  fireEvent.click(
    button("Codex · Stopped after 40s · 1 not finished · 1 step"),
  );
  expect(document.querySelector(".chat-stretch-row")).toBeNull();
  expect(button("Run npm run test:all, Not finished")).toBeTruthy();
  expect(
    screen.getByText("You stopped this turn. Edits already made are kept."),
  ).toBeTruthy();
});

test("a turn ticketd stopped for a take-over says so, not that ticketd quit", async () => {
  await open(
    one({ id: "c1", title: "Migrate" }, [
      youSaid,
      turnTiming("quit", "2026-11-10T10:00:40Z"),
      { id: "t1", at, kind: "marker", reason: "taken_over", turn_id: "t1" },
    ]),
    "Migrate",
  );
  expect(
    await screen.findByText(
      "You took this run over. Edits already made are kept.",
    ),
  ).toBeTruthy();
  expect(screen.queryByText(/ticketd quit/)).toBeNull();
});

test("a turn ticketd stopped because the Chat was trashed says so in its own words", async () => {
  await open(
    one({ id: "c1", title: "Migrate" }, [
      youSaid,
      turnTiming("quit", "2026-11-10T10:00:40Z"),
      { id: "t1", at, kind: "marker", reason: "trashed", turn_id: "t1" },
    ]),
    "Migrate",
  );
  expect(
    await screen.findByText(
      "Stopped when the Chat was moved to the trash. Edits already made are kept.",
    ),
  ).toBeTruthy();
});

test("a failure message without a full stop still ends its sentence", async () => {
  const client = await open(one({ id: "c1", title: "Migrate" }), "Migrate");
  act(() =>
    client.patch("c1", {
      problem: {
        kind: "failed",
        message: "The Claude bridge did not answer open within 30 seconds",
      },
    }),
  );
  expect(
    (await screen.findByText("Codex stopped with an error")).closest(
      '[data-slot="alert"]',
    )?.textContent,
  ).toContain(
    "The Claude bridge did not answer open within 30 seconds. What it finished before that is kept;",
  );
});

test("while a turn runs its steps show as they start, and the working line only between steps", async () => {
  // The elapsed label tests the supplied timestamps, not time spent rendering.
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date("2026-11-10T10:00:12Z"));
  const client = await open(
    one(
      {
        id: "c1",
        title: "Limiter",
        activity: "working",
        doing: { label: "Working", since: at },
      },
      [
        youSaid,
        turnTiming("active"),
        inTurn({
          id: "s1",
          at,
          kind: "steps",
          steps: [
            {
              kind: "run",
              target: "npm test",
              command: "npm test",
              state: "running",
              started_at: new Date(Date.now() - 12_000).toISOString(),
            },
          ],
        }),
      ],
    ),
  );
  // Nothing folds while it runs; the running row carries the turn's one spinner.
  noButton(/Worked/);
  const running = button("Running npm test");
  expect(running.textContent).toBe("Running npm test · 12s");
  expect(running.querySelector(".ui-spin")).toBeTruthy();
  expect(working()).toBeUndefined();
  act(() =>
    client.push(
      "c1",
      inTurn({
        id: "s1",
        at,
        kind: "steps",
        steps: [{ kind: "run", target: "npm test", command: "npm test" }],
      }),
    ),
  );
  expect(button("Ran npm test")).toBeTruthy();
  // MOTION-9: the line waits a moment, so steps close together keep the slot.
  expect(working()).toBeUndefined();
  expect(
    await waitFor(() => {
      const line = working();
      if (!line) throw new Error("not yet");
      return line;
    }),
  ).toMatch(/^Working for \d/);
});

test("shows interim commits and a folded stretch before the current Step", async () => {
  const client = await open(
    one({ id: "live-commit", title: "Limiter", activity: "working" }, [
      youSaid,
      turnTiming("active"),
      stepItem(
        "internal-context",
        { kind: "other", target: "Workspace context injection" },
        "running",
      ),
      inTurn(reply("progress", "The limiter is in. Checking the boundary.")),
      readFile("read"),
      inTurn({
        id: "commit",
        at,
        kind: "steps",
        steps: [
          {
            kind: "run",
            target: 'git commit -m "Add limiter"',
            command: 'git commit -m "Add limiter"',
            output: "[fix/limiter b12c34d] Add limiter",
            state: "done",
            exit_code: 0,
          },
        ],
      }),
      inTurn({
        id: "test",
        at,
        kind: "steps",
        steps: [
          {
            kind: "run",
            target: "npm test",
            command: "npm test",
            state: "running",
          },
        ],
      }),
    ]),
  );
  const log = conversation();
  const folded = await log.findByRole("button", {
    name: "Read 1 file and ran 1 command",
  });
  const commit = log.getByRole("article", { name: "Commit b12c34d" });
  const current = log.getByRole("button", { name: "Running npm test" });
  expect(folded.getAttribute("aria-expanded")).toBe("false");
  expect(
    commit.compareDocumentPosition(folded) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(
    folded.compareDocumentPosition(current) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(
    log.getByText("The limiter is in. Checking the boundary."),
  ).toBeTruthy();
  fireEvent.click(folded);
  expect(folded.getAttribute("aria-expanded")).toBe("true");
  expect(
    log.getByRole("button", { name: "Open src/auth/limiter.ts" }),
  ).toBeTruthy();
  expect(log.getByRole("button", { name: "Running npm test" })).toBe(current);
  act(() =>
    client.push(
      "live-commit",
      inTurn(reply("later-progress", "The tests are still running.")),
    ),
  );
  expect(log.getByText("The tests are still running.")).toBeTruthy();
  expect(log.getByRole("button", { name: "Running npm test" })).toBe(current);
  expect(
    log
      .getByRole("article", { name: "Commit b12c34d" })
      .compareDocumentPosition(current) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
});

test.each(["standard", "summary"] as const)(
  "an open live commit keeps focus and joins related results after settlement in %s",
  async (density) => {
    setTranscriptDetail(density);
    const chatId = `inspected-commit-${density}`;
    try {
      const client = await open(
        one({ id: chatId, title: "Limiter", activity: "working" }, [
          youSaid,
          turnTiming("active"),
          stepItem("build", { kind: "run", target: "npm run build" }),
          stepItem("commit", {
            kind: "run",
            target:
              'git commit -m "Add limiter" -m "Keep calls within the quota."',
            output: "[fix/limiter b12c34d] Add limiter",
          }),
          stepItem("test", npmTest, "running"),
        ]),
      );
      const log = conversation();
      const card = log.getByRole("article", { name: "Commit b12c34d" });
      fireEvent.click(
        within(card).getByRole("button", { name: /^Add limiter/ }),
      );
      const copy = within(card).getByRole("button", { name: "Copy SHA" });
      copy.focus();
      const detailsStay = () => {
        expect(log.getByRole("article", { name: "Commit b12c34d" })).toBe(card);
        expect(
          within(card).getByText("Keep calls within the quota."),
        ).toBeTruthy();
        expect(document.activeElement).toBe(copy);
      };

      act(() =>
        client.push(
          chatId,
          inTurn(reply("progress", "Reviewing the test results.")),
        ),
      );
      act(() => client.push(chatId, stepItem("test", npmTest)));
      detailsStay();

      const lint: Step = {
        kind: "run",
        target: "npm run lint",
        output: "Checking project files",
      };
      act(() => client.push(chatId, stepItem("lint", lint, "running")));
      expect(button("Running npm run lint")).toBeTruthy();
      detailsStay();

      act(() => {
        client.push(chatId, stepItem("lint", lint));
        client.push(chatId, {
          id: "files",
          at,
          kind: "files",
          turn_id: "t1",
          state: "ended",
          files: [
            {
              path: "src/auth/limiter.ts",
              open_path: "/work/src/auth/limiter.ts",
              kind: "modified",
              confirmed: true,
            },
          ],
        });
        client.push(
          chatId,
          inTurn({
            id: "records",
            at,
            kind: "records",
            changes: [
              {
                kind: "status",
                reference: "T-12",
                title: "Rate-limit failed login attempts",
                from: "In progress",
                to: "In review",
              },
            ],
          }),
        );
        client.push(chatId, inTurn(reply("final", "The limiter is ready.")));
        client.push(chatId, turnTiming("completed", "2026-11-10T10:00:30Z"));
      });
      expect(await screen.findByText("The limiter is ready.")).toBeTruthy();
      detailsStay();
      const results = log.getByRole("group", { name: "Turn results" });
      expect(results.contains(card)).toBe(true);
      expect(
        within(results).getByText("Rate-limit failed login attempts"),
      ).toBeTruthy();
      expect(
        within(results).getByRole("button", { name: "1 file changed" }),
      ).toBeTruthy();
      if (density === "summary") {
        expect(log.queryByRole("button", { name: "Ran npm test" })).toBeNull();
        expect(log.queryByRole("button", { name: /changed t-12/i })).toBeNull();
      }

      const disclosure = within(card).getByRole("button", {
        name: /^Add limiter/,
      });
      disclosure.focus();
      fireEvent.click(disclosure);
      expect(document.activeElement).toBe(disclosure);
      expect(log.getByRole("group", { name: "Turn results" })).toBe(results);
      const copyReply = log.getByRole("button", { name: "Copy response" });
      act(() => copyReply.focus());
      expect(document.activeElement).toBe(copyReply);
      const settledResults = log.getByRole("group", { name: "Turn results" });
      expect(
        log
          .getByText("The limiter is ready.")
          .compareDocumentPosition(settledResults) &
          Node.DOCUMENT_POSITION_FOLLOWING,
      ).toBeTruthy();
      expect(
        within(settledResults).getByRole("article", { name: "Commit b12c34d" }),
      ).toBeTruthy();
      expect(
        within(settledResults).getByRole("button", { name: "Open T-12" }),
      ).toBeTruthy();
      vi.spyOn(client, "turnChanges").mockResolvedValue({
        files: [
          {
            path: "src/auth/limiter.ts",
            paths: ["src/auth/limiter.ts", "/work/src/auth/limiter.ts"],
            diffs: [],
            from: null,
            incomplete: true,
          },
        ],
        commands: [],
        incomplete: false,
      });
      fireEvent.click(
        within(settledResults).getByRole("button", { name: "1 file changed" }),
      );
      await screen.findByRole("tab", { name: "Turn Changes", selected: true });
      const stage = await screen.findByRole("region", {
        name: "Recorded file changes",
      });
      expect(
        within(stage).getByRole("heading", { name: /limiter\.ts/ }),
      ).toBeTruthy();
    } finally {
      setTranscriptDetail("standard");
    }
  },
);

test("an answered approval folds into its step row, which says the decision", async () => {
  await open(
    one({ id: "c1", title: "Limiter", activity: "working" }, [
      youSaid,
      turnTiming("active"),
      inTurn({
        ...approval,
        state: "answered",
        outcome: "You allowed this for this session",
        folded: true,
      }),
      inTurn({
        id: "s1",
        at,
        kind: "steps",
        steps: [
          {
            ...failedRun,
            state: "done",
            output: null,
            truncated: null,
            decision: "You allowed this for this session",
          },
        ],
      }),
    ]),
  );
  const row = button("Ran npm run test:all");
  const described = document.getElementById(
    row.getAttribute("aria-describedby") ?? "",
  );
  expect(described?.textContent).toBe("You allowed this for this session");
  expect(screen.queryByText(/Allowed ·/)).toBeNull();
});

test("what the agent changed in ticketd is a step row, verb first", async () => {
  await open(
    one({ id: "records-step", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:30Z"),
      inTurn({
        id: "rec1",
        at,
        kind: "records",
        changes: [
          {
            kind: "status",
            reference: "T-12",
            title: "Rate-limit failed login attempts",
            from: "In progress",
            to: "In review",
          },
          { kind: "update", reference: "T-12", excerpt: "Limiter is in" },
        ],
      }),
    ]),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Changed T-12" }));
  expect(document.querySelector(".chat-stretch-row")).toBeNull();
  const body = screen.getByRole("group", { name: "Changed T-12" });
  expect(body.textContent).toContain("Moved T-12 to In review");
  expect(body.textContent).toContain("Posted an update on T-12");
  expect(within(body).getAllByText("T-12")[0]?.dataset.slot).toBe("reference");
});

test("/ at the start of a message lists the harness's own commands", async () => {
  const snapshotReady = deferred<void>();
  await open(
    one({
      id: "cmds",
      title: "Limiter",
      commands: [{ name: "review", description: "Review a pull request" }],
    }),
    undefined,
    {
      wrapClient: (client) => ({
        ...client,
        async openChat(...args) {
          await snapshotReady.promise;
          return client.openChat(...args);
        },
      }),
    },
  );
  snapshotReady.resolve();
  const message = await screen.findByRole("textbox", { name: "Message Codex" });
  fireEvent.change(message, { target: { value: "/rev" } });
  expect(await screen.findByText("Codex commands")).toBeTruthy();
  expect(screen.getByRole("option", { name: /review/ })).toBeTruthy();
});

test("a sent message keeps its mentions as links and its quotes as quotes", async () => {
  const t14 = {
    kind: "ticket" as const,
    id: "t14",
    reference: "T-14",
    title: "Show the remaining wait time",
    status: "Todo",
  };
  const doc = { kind: "document" as const, id: "d1", title: "Login spec" };
  await open(
    one(
      {
        id: "sent",
        title: "Limiter",
        links: [t14, doc],
        trashed_links: ["d1"],
      },
      [
        {
          ...youSaid,
          text: "> From T-12 · Description:\n> keep it short\n\nLook at T-14 and Login spec",
        },
      ],
    ),
  );
  const message = document.querySelector<HTMLElement>(".chat-you")!;
  expect(within(message).getByRole("button", { name: "T-14" })).toBeTruthy();
  expect(message.textContent).toContain("Login spec (in Trash)");
  expect(
    within(message).queryByRole("button", { name: "Login spec" }),
  ).toBeNull();
  const quote = message.querySelector("blockquote")!;
  expect(quote.textContent).toBe("T-12 · Descriptionkeep it short");
  expect(message.textContent).not.toContain("> From");
});

test("a receipt names a trashed or deleted record instead of linking it", async () => {
  await open(
    one({ id: "gone", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:30Z"),
      inTurn({
        id: "rec1",
        at,
        kind: "records",
        changes: [
          {
            kind: "status",
            reference: "T-12",
            title: "Rate-limit failed login attempts",
            from: "In progress",
            to: "In review",
          },
          { kind: "update", reference: "T-13", excerpt: "Limiter is in" },
        ],
        gone: ["trashed", "deleted"],
      }),
    ]),
  );
  const row = document.querySelector<HTMLElement>(".chat-records")!;
  expect(row.textContent).toContain("Moved T-12 (in Trash) to In review");
  expect(row.textContent).toContain("Posted an update on T-13 (deleted)");
  expect(within(row).queryByRole("button", { name: "T-12" })).toBeNull();
});

test("a finished turn's record changes are one receipt row under it, whose more opens the fold", async () => {
  // Its own Chat: fold toggles are remembered by Chat for the session.
  await open(
    one({ id: "receipt", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:30Z"),
      inTurn({
        id: "rec1",
        at,
        kind: "records",
        changes: [
          {
            kind: "status",
            reference: "T-12",
            title: "Rate-limit failed login attempts",
            from: "In progress",
            to: "In review",
          },
          { kind: "update", reference: "T-12", excerpt: "Limiter is in" },
          { kind: "document", document_id: "d9", title: "Reset email copy" },
          { kind: "update", reference: "T-14", excerpt: "Rollout ready" },
        ],
      }),
    ]),
  );
  // Outside the folded turn: two sentences whose references open, then 1 more.
  expect(screen.queryByRole("group", { name: "Changed 3 records" })).toBeNull();
  expect(screen.getAllByRole("button", { name: "T-12" })).toHaveLength(2);
  expect(document.querySelector(".chat-records-items")?.textContent).toBe(
    "Moved T-12 to In review · Posted an update on T-12",
  );
  fireEvent.click(button("1 more"));
  // The turn's fold opens directly at one level: no nested stretch row.
  expect(document.querySelector(".chat-stretch-row")).toBeNull();
  expect(
    screen.getByRole("group", { name: "Changed 3 records" }).textContent,
  ).toContain("Created the Document Reset email copy");
});

test("more keeps the turn's fold open with all record changes revealed when already open", async () => {
  await open(
    one({ id: "receipt-open", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:30Z"),
      inTurn({
        id: "rec1",
        at,
        kind: "records",
        changes: [
          { kind: "update", reference: "T-12", excerpt: "Limiter is in" },
          { kind: "update", reference: "T-13", excerpt: "Tests pass" },
          { kind: "document", document_id: "d9", title: "Reset email copy" },
          { kind: "update", reference: "T-14", excerpt: "Rollout ready" },
        ],
      }),
    ]),
  );
  fireEvent.click(button("Changed 4 records"));
  expect(document.querySelector(".chat-stretch-row")).toBeNull();
  expect(
    screen.getByRole("group", { name: "Changed 4 records" }).textContent,
  ).toContain("Created the Document Reset email copy");
  fireEvent.click(button("1 more"));
  expect(
    screen.getByRole("group", { name: "Changed 4 records" }).textContent,
  ).toContain("Created the Document Reset email copy");
});

test("a ticket moved twice in a turn reads as the host's net move in the receipt row", async () => {
  const status = (from: string, to: string) => ({
    kind: "status" as const,
    reference: "T-12",
    title: "Improve the export dialog",
    from,
    to,
  });
  const update = {
    kind: "update" as const,
    reference: "T-12",
    excerpt: "Started",
  };
  await open(
    one({ id: "netted", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:30Z"),
      inTurn({
        id: "rec1",
        at,
        kind: "records",
        changes: [status("Todo", "In progress"), update],
        net: [status("Todo", "In progress"), update],
      }),
      inTurn({
        id: "rec2",
        at,
        kind: "records",
        changes: [status("In progress", "In review")],
        // The host nets the whole turn on its last call.
        net: [status("Todo", "In review"), update],
      }),
    ]),
  );
  expect(document.querySelector(".chat-records-items")?.textContent).toBe(
    "Moved T-12 to In review · Posted an update on T-12",
  );
  // Two sentences: nothing more to open.
  expect(screen.queryByRole("button", { name: /more/ })).toBeNull();
  // The fold still lists each change as its own step row.
  fireEvent.click(button("Changed T-12"));
  expect(document.querySelector(".chat-stretch-row")).toBeNull();
  const fold = screen.getByRole("group", { name: "Changed T-12" });
  expect(fold.textContent).toContain("Moved T-12 to In progress");
  expect(fold.textContent).toContain("Moved T-12 to In review");
});

test("a receipt from an older host, with no net list, says each change", async () => {
  const status = (from: string, to: string) => ({
    kind: "status" as const,
    reference: "T-12",
    title: "Improve the export dialog",
    from,
    to,
  });
  await open(
    one({ id: "older-host", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:30Z"),
      inTurn({
        id: "rec1",
        at,
        kind: "records",
        changes: [status("Todo", "In progress"), status("In progress", "Done")],
      }),
    ]),
  );
  await waitFor(() =>
    expect(document.querySelector(".chat-records-items")?.textContent).toBe(
      "Moved T-12 to In progress · Moved T-12 to Done",
    ),
  );
});

/** The queue's head line; its count is an element of its own. */
const queueHead = (text: string | RegExp) =>
  screen.getByText((_, element) => {
    const said = element?.textContent ?? "";
    return (
      element?.tagName === "SPAN" &&
      (typeof text === "string" ? said === text : text.test(said))
    );
  });

/** Sizes a transcript as a browser would, which jsdom does not. */
function sized(scroller: HTMLElement, height: number, content: number) {
  Object.defineProperty(scroller, "clientHeight", {
    configurable: true,
    value: height,
  });
  Object.defineProperty(scroller, "scrollHeight", {
    configurable: true,
    value: content,
  });
}

test("scrolling up stops following; Jump to latest resumes it", async () => {
  await open(
    one({ id: "scroll-follow", title: "Limiter" }, [reply("r1", "Hello")]),
  );
  const scroller = document.querySelector<HTMLElement>(".chat-scroll")!;
  const jump = document.querySelector<HTMLElement>(".chat-jump")!;
  // Following: the control is hidden and out of reach.
  expect(jump.hasAttribute("inert")).toBe(true);
  sized(scroller, 200, 1000);
  scroller.scrollTop = 800;
  fireEvent.scroll(scroller);
  // The reader's wheel, not just a smaller offset, stops following.
  fireEvent.wheel(scroller, { deltaY: -500 });
  scroller.scrollTop = 300;
  fireEvent.scroll(scroller);
  expect(jump.hasAttribute("inert")).toBe(false);
  fireEvent.click(within(jump).getByRole("button", { name: "Jump to latest" }));
  expect(scroller.scrollTop).toBe(1000);
  expect(jump.hasAttribute("inert")).toBe(true);
  // At the bottom again, scrolling there also resumes it.
  fireEvent.wheel(scroller, { deltaY: -500 });
  scroller.scrollTop = 300;
  fireEvent.scroll(scroller);
  expect(jump.hasAttribute("inert")).toBe(false);
  fireEvent.wheel(scroller, { deltaY: 495 });
  scroller.scrollTop = 795;
  fireEvent.scroll(scroller);
  expect(jump.hasAttribute("inert")).toBe(true);
});

test("opening Steps at the bottom pauses following until Jump to latest", async () => {
  await open(
    one({ id: "scroll-inspect", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:02:13Z"),
      inTurn({ id: "s1", at, kind: "steps", steps: [failedRun] }),
      inTurn(reply("r1", "The limiter is in.")),
    ]),
  );
  const jump = document.querySelector<HTMLElement>(".chat-jump")!;
  const work = button("Run npm run test:all, Failed");
  expect(jump.hasAttribute("inert")).toBe(true);
  fireEvent.click(work);
  expect(work.getAttribute("aria-expanded")).toBe("true");
  expect(jump.hasAttribute("inert")).toBe(false);
  fireEvent.click(within(jump).getByRole("button", { name: "Jump to latest" }));
  expect(jump.hasAttribute("inert")).toBe(true);
  expect(work.getAttribute("aria-expanded")).toBe("true");
});

test("what arrived while the Chat was not open is marked New, never your own message", async () => {
  // Everything in a window of this height counts as seen, and the window has focus.
  const height = vi
    .spyOn(HTMLElement.prototype, "clientHeight", "get")
    .mockReturnValue(600);
  const focused = vi.spyOn(document, "hasFocus").mockReturnValue(true);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 100, 40),
  );
  try {
    const client = await open(
      one({ id: "c1", title: "Limiter" }, [youSaid, inTurn(reply("r1", "Hi"))]),
    );
    await waitFor(() => expect(client.readThroughs.at(-1)).toBe("r1"));
    openMenu("Chat actions");
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Close Chat" }),
    );
    await screen.findByRole("heading", { name: "What should we work on?" });
    client.push("c1", { ...youSaid, id: "u2", text: "And the IPs?" });
    client.push("c1", reply("r2", "Done for IPs too."));
    fireEvent.click(await screen.findByRole("button", { name: /^Limiter/ }));
    const marker = await screen.findByRole("separator", {
      name: /^New since/,
    });
    // The marker sits above the reply, not above your own message.
    const reply2 = conversation().getByText("Done for IPs too.");
    const you2 = conversation().getByText("And the IPs?");
    expect(
      marker.compareDocumentPosition(reply2) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(
      marker.compareDocumentPosition(you2) & Node.DOCUMENT_POSITION_PRECEDING,
    ).toBeTruthy();
    await waitFor(() => expect(client.readThroughs.at(-1)).toBe("r2"));
    expect(marker.isConnected).toBe(true);
    expect(marker.textContent).toMatch(/ · 1 message$/);
    openMenu("Chat actions");
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Close Chat" }),
    );
    await screen.findByRole("heading", { name: "What should we work on?" });
    fireEvent.click(await screen.findByRole("button", { name: /^Limiter/ }));
    expect(await screen.findByText("Done for IPs too.")).toBeTruthy();
    expect(screen.queryByRole("separator", { name: /^New since/ })).toBeNull();
  } finally {
    height.mockRestore();
    focused.mockRestore();
  }
});

test("the New marker follows the read-through position the host kept, also after a restart", async () => {
  // A Chat read through r1 in an earlier run of ticketd; this session never saw it.
  const client = await open(
    one({ id: "c1", title: "Limiter", read_through: "r1" }, [
      youSaid,
      inTurn(reply("r1", "Hi")),
      reply("r2", "Done for IPs too."),
    ]),
  );
  const marker = await screen.findByRole("separator", {
    name: /^New since/,
  });
  const reply2 = conversation().getByText("Done for IPs too.");
  expect(
    conversation().getByText("Hi").compareDocumentPosition(marker) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(
    marker.compareDocumentPosition(reply2) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  // What comes into view in a focused window is kept with the Chat.
  const height = vi
    .spyOn(HTMLElement.prototype, "clientHeight", "get")
    .mockReturnValue(600);
  const focused = vi.spyOn(document, "hasFocus").mockReturnValue(true);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(0, 0, 100, 40),
  );
  try {
    const sent = client.readThroughs.length;
    fireEvent.scroll(document.querySelector<HTMLElement>(".chat-scroll")!);
    // Kept once scrolling pauses, not on every scroll event.
    expect(client.readThroughs).toHaveLength(sent);
    await waitFor(() => expect(client.readThroughs.at(-1)).toBe("r2"));
  } finally {
    height.mockRestore();
    focused.mockRestore();
  }
});

test("a return to a running Turn marks the unread work inside that Turn", async () => {
  const edit: Step = {
    kind: "edit",
    target: "limiter.ts",
    targets: [{ text: "limiter.ts" }],
    pictures: [
      {
        id: "3ffd3ee1-4682-4c90-a726-99bbeb7571d7",
        kind: "screenshot",
        width: 1,
        height: 1,
      },
    ],
    state: "done",
  };
  const client = await open(
    one({ id: "c1", title: "Limiter", read_through: "r1" }, [
      youSaid,
      turnTiming("active"),
      inTurn(reply("r1", "The rate limit is in place.")),
      inTurn({ id: "s1", at, kind: "steps", steps: [edit, edit] }),
      inTurn(reply("r2", "Now checking retries.")),
    ]),
  );
  const marker = await screen.findByRole("separator", { name: /New since/ });
  expect(marker.textContent).toMatch(
    /^New since .+ · 1 message · 1 image · 1 changed file$/,
  );
  const turn = within(marker.closest<HTMLElement>(".chat-turn-unit")!);
  expect(
    turn
      .getByText("The rate limit is in place.")
      .compareDocumentPosition(marker) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(
    marker.compareDocumentPosition(turn.getByText("Now checking retries.")) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  act(() => client.push("c1", inTurn(reply("r3", "The retry now works."))));
  expect(await screen.findByText(/The retry now works\./)).toBeTruthy();
  expect(marker.textContent).toMatch(
    / · 1 message · 1 image · 1 changed file$/,
  );
  act(() => client.push("c1", turnTiming("completed", "2026-11-10T10:03:00Z")));
  expect(
    await screen.findByRole("separator", { name: /^New since/ }),
  ).toBeTruthy();
});

test("leaving midway through a running Turn remembers the last visible item", async () => {
  const height = vi
    .spyOn(HTMLElement.prototype, "clientHeight", "get")
    .mockReturnValue(600);
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
  try {
    const client = await open(
      one({ id: "partial", title: "Partly read" }, [
        youSaid,
        turnTiming("active"),
        inTurn(reply("r1", "I found the cause.")),
        inTurn({ id: "s1", at, kind: "steps", steps: [failedRun] }),
        inTurn(reply("r2", "The retry now works.")),
      ]),
    );
    for (const [key, top] of [
      ["r1", 300],
      ["r2", 900],
    ] as const) {
      const row = document.querySelector<HTMLElement>(
        `[data-anchor="${key}"]`,
      )!;
      vi.spyOn(row, "getBoundingClientRect").mockReturnValue(
        new DOMRect(0, top, 100, 50),
      );
    }
    const step = document.querySelector<HTMLElement>(
      ".chat-stretch-row, [data-step-row]",
    )!;
    vi.spyOn(step, "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 650, 100, 50),
    );
    focus.mockReturnValue(true);
    fireEvent.scroll(document.querySelector<HTMLElement>(".chat-scroll")!);
    await waitFor(() => expect(client.readThroughs.at(-1)).toBe("r1"));
  } finally {
    height.mockRestore();
    focus.mockRestore();
  }
});

test("opening a long Turn restores its divider from an earlier page before advancing the cursor", async () => {
  const page = deferred<void>();
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(240);
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(2000);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    function (this: HTMLElement) {
      const scrolled = this.closest(".chat-scroll")?.scrollTop ?? 0;
      return new DOMRect(
        0,
        this.matches(".chat-divider")
          ? 500 - scrolled
          : this.dataset.seen
            ? 900 - scrolled
            : 0,
        600,
        40,
      );
    },
  );
  const client = await open(
    one({ id: "paged", title: "Long running Turn", read_through: "r1" }, [
      youSaid,
      turnTiming("active"),
      inTurn(reply("r1", "Already read this.")),
      inTurn(reply("r2", "The first unread message.")),
      ...Array.from({ length: 400 }, (_, index) =>
        inTurn({
          id: `s${index}`,
          at,
          kind: "steps",
          steps: [{ kind: "run", target: "npm test" }],
        }),
      ),
      inTurn(reply("r3", "Another unread message.")),
    ]),
    undefined,
    {
      wrapClient(client) {
        const loadEarlier = client.loadEarlier.bind(client);
        vi.spyOn(client, "loadEarlier").mockImplementation(async (...args) => {
          await page.promise;
          return loadEarlier(...args);
        });
        return client;
      },
    },
  );
  expect(screen.queryByRole("separator", { name: /^New since/ })).toBeNull();
  await waitFor(() => expect(client.loadEarlier).toHaveBeenCalledTimes(1));
  expect(client.readThroughs).toEqual([]);
  expect(document.querySelector(".chat-scroll")?.scrollTop).toBe(0);
  act(() =>
    client.push("paged", inTurn(reply("r4", "Arrived on this visit."))),
  );
  await act(async () => page.resolve());
  const marker = await screen.findByRole("separator", {
    name: /^New since.* · 2 messages$/,
  });
  expect(client.loadEarlier).toHaveBeenCalledTimes(2);
  expect(
    conversation()
      .getByText("Already read this.")
      .compareDocumentPosition(marker) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(
    marker.compareDocumentPosition(
      conversation().getByText("The first unread message."),
    ) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(document.querySelector(".chat-scroll")?.scrollTop).toBe(440);
});

test("opening stops loading earlier pages when the saved item is unavailable", async () => {
  const client = await open(
    one(
      { id: "c1", title: "Missing reading position", read_through: "missing" },
      [
        reply("oldest", "First available reply."),
        ...Array.from({ length: 200 }, (_, index) =>
          reply(`r${index}`, `Reply ${index}`),
        ),
      ],
    ),
    undefined,
    {
      wrapClient(client) {
        vi.spyOn(client, "loadEarlier");
        return client;
      },
    },
  );
  expect(await screen.findByText("First available reply.")).toBeTruthy();
  expect(client.loadEarlier).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("separator", { name: /^New since/ })).toBeNull();
});

test("a finished Turn opens at the unread Step even though it normally folds", async () => {
  await open(
    one({ id: "c1", title: "Finished while away", read_through: "s1" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:03:00Z"),
      inTurn({
        id: "s1",
        at: "",
        kind: "steps",
        steps: [{ kind: "run", target: "npm test" }],
      }),
      inTurn({
        id: "s2",
        at: "",
        kind: "steps",
        steps: [{ kind: "run", target: "npm run lint" }],
      }),
      inTurn(reply("r2", "Both checks are done.")),
    ]),
  );
  const marker = await screen.findByRole("separator", {
    name: /Finished while you were away/,
  });
  const steps = document.querySelectorAll(".chat-turn-unit [data-step-row]");
  expect(steps).toHaveLength(2);
  expect(
    steps[0]!.compareDocumentPosition(marker) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(
    marker.compareDocumentPosition(steps[1]!) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
});

test.each([
  { order: "after", items: ["r1", "files"], marker: / · 1 changed file$/ },
  { order: "before", items: ["files", "r1"], marker: / · 1 message$/ },
])(
  "reading a file report recorded $order the reply clears the divider on the next visit",
  async ({ order, items, marker: label }) => {
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(600);
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 0, 100, 40),
    );
    const recorded: Record<string, TranscriptItem> = {
      r1: inTurn(reply("r1", "Here is the change.")),
      files: {
        id: "files",
        at: "",
        kind: "files",
        turn_id: "t1",
        state: "ended",
        files: [
          {
            path: "limiter.ts",
            open_path: "/work/limiter.ts",
            kind: "modified",
            confirmed: true,
          },
          {
            path: "possible.ts",
            open_path: "/work/possible.ts",
            kind: "modified",
            confirmed: false,
          },
        ],
      },
    };
    const client = await open(
      one({ id: "c1", title: "Read report", read_through: items[0] }, [
        youSaid,
        turnTiming("completed", "2026-11-10T10:03:00Z"),
        ...items.map((id) => recorded[id]!),
      ]),
    );
    const marker = await screen.findByRole("separator", {
      name: label,
    });
    expect(
      conversation()
        .getByText("Here is the change.")
        .compareDocumentPosition(marker) &
        (order === "after"
          ? Node.DOCUMENT_POSITION_FOLLOWING
          : Node.DOCUMENT_POSITION_PRECEDING),
    ).toBeTruthy();
    await waitFor(() => expect(client.readThroughs.at(-1)).toBe(items[1]), {
      timeout: 3000,
    });
    openMenu("Chat actions");
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Close Chat" }),
    );
    await screen.findByRole("heading", { name: "What should we work on?" });
    fireEvent.click(
      await screen.findByRole("button", { name: /^Read report/ }),
    );
    expect(await screen.findByText("Here is the change.")).toBeTruthy();
    expect(screen.queryByRole("separator", { name: label })).toBeNull();
  },
);

test("a response is saved as a Document only when asked", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter" }, [
      reply("r1", "# Login rate limiter\n\nWhat was built."),
    ]),
  );
  fireEvent.click(button("Save as Document"));
  const dialog = await screen.findByRole("dialog", {
    name: "Save as Document",
  });
  expect(within(dialog).getByLabelText("Title")).toHaveProperty(
    "value",
    "Login rate limiter",
  );
  expect(client.savedDocuments).toEqual([]);
  fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
  // CH-33: said once in the pane's status line, never left above the composer.
  const confirmation = await screen.findByText(
    "Saved “Login rate limiter” to Documents",
  );
  expect(client.savedDocuments).toEqual(["Login rate limiter"]);
  expect(confirmation.closest(".chat-dock")).toBeNull();
});

/** With no links there is no chip row: the Chat actions menu links one. */
const linkFromMenu = async () => {
  openMenu("Chat actions");
  fireEvent.click(
    await screen.findByRole("menuitem", {
      name: "Link a record…",
    }),
  );
};

test("the link picker can attach a Plan to an existing Chat and open it", async () => {
  const openPlan = vi.fn();
  await open(one({ id: "c1", title: "Limiter" }), undefined, {
    openPlan,
    extraRecords: [{ kind: "plan", id: "plan1", title: "Release check" }],
  });
  await linkFromMenu();
  fireEvent.change(
    await screen.findByLabelText(
      "Search tickets, Documents, Plans and Projects by title or reference",
    ),
    { target: { value: "release check" } },
  );
  fireEvent.click(await screen.findByRole("option", { name: "Release check" }));
  fireEvent.click(button(/^Details/));
  const details = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  fireEvent.click(
    await within(details).findByRole("button", {
      name: "Open the Plan Release check",
    }),
  );
  expect(openPlan).toHaveBeenCalledWith("plan1");
});

test("records are linked by title and unlinked from Details", async () => {
  await open(one({ id: "c1", title: "Limiter" }));
  expect(screen.queryByRole("group", { name: "Linked records" })).toBeNull();
  await linkFromMenu();
  fireEvent.change(
    await screen.findByLabelText(
      "Search tickets, Documents, Plans and Projects by title or reference",
    ),
    { target: { value: "wait" } },
  );
  fireEvent.click(await screen.findByRole("option", { name: /T-14/ }));
  fireEvent.click(button(/^Details/));
  const details = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  const links = within(
    await within(details).findByRole("group", { name: "Linked records" }),
  );
  const row = await links.findByRole("button", {
    name: "Open T-14 Show the remaining wait time",
  });
  fireEvent.contextMenu(row);
  fireEvent.click(await screen.findByRole("menuitem", { name: "Remove link" }));
  await waitFor(() =>
    expect(
      within(details).queryByRole("button", {
        name: "Open T-14 Show the remaining wait time",
      }),
    ).toBeNull(),
  );
});

const contextSample = {
  used: 164_000,
  window: 200_000,
  categories: [],
  at: Date.now(),
};

test("the context button carries no native title; its path is the shared tooltip", () => {
  const client = createMockChatClient({});
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <StatusLineRegion>
          <ChatContext chat={chatState({ id: "c1", title: "Limiter" })} />
        </StatusLineRegion>
      </ChatProvider>
    </ChatClientContext>,
  );
  expect(button(/^Folder web-app/).hasAttribute("title")).toBe(false);
});

test("Check again shows only while the harness isn't ready, and a failed recheck says so", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", context: contextSample }),
  );
  fireEvent.click(button(/^Context window:/));
  let popover = await screen.findByRole("dialog", { name: "Chat context" });
  expect(await within(popover).findByText("Signed in")).toBeTruthy();
  expect(
    within(popover).queryByRole("button", { name: "Check again" }),
  ).toBeNull();
  fireEvent.keyDown(popover, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  // Esc from the composer context counter returns focus to the message box.
  expect(document.activeElement).toBe(composer());

  client.setHarnesses([
    { id: "codex", name: "Codex", status: "not_signed_in" },
  ]);
  fireEvent.click(button(/^Context window:/));
  popover = await screen.findByRole("dialog", { name: "Chat context" });
  expect(await within(popover).findByText("Not signed in")).toBeTruthy();
  client.harnesses = () => Promise.reject(new Error("probe failed"));
  fireEvent.click(within(popover).getByRole("button", { name: "Check again" }));
  expect(await within(popover).findByText("Couldn't check")).toBeTruthy();
  expect(within(popover).queryByText("Not signed in")).toBeNull();
});

test("Chat context shows its named login when System login is signed out", async () => {
  const work = { id: "8a816453-4463-48ae-83da-3d2c52234f4a", name: "Work" };
  await open(
    one({
      id: "c1",
      title: "Work Chat",
      codex_account: work,
      context: contextSample,
    }),
    undefined,
    {
      wrapClient: (client) => ({
        ...client,
        harnesses: async () => [
          {
            id: "codex",
            name: "Codex",
            status: "not_signed_in",
            usable: false,
          },
        ],
        trackCodexAccounts: async (ids) =>
          ids.map((id) => ({
            account_id: id,
            harness_id: "codex",
            status: {
              id: "codex",
              name: "Codex",
              status: "ready",
              usable: true,
            },
          })),
      }),
    },
  );
  fireEvent.click(button(/^Context window:/));
  const context = await screen.findByRole("dialog", { name: "Chat context" });
  expect(await within(context).findByText("Signed in")).toBeTruthy();
  expect(within(context).queryByText("Not signed in")).toBeNull();
});

test("a check that never answers reads as Couldn't check after a while", async () => {
  await open(
    one({ id: "c1", title: "Limiter", context: contextSample }),
    undefined,
    {
      wrapClient: (client) => ({
        ...client,
        harnesses: () => new Promise(() => {}),
      }),
    },
  );
  vi.useFakeTimers();
  try {
    fireEvent.click(button(/^Context window:/));
    const popover = screen.getByRole("dialog", { name: "Chat context" });
    expect(within(popover).getByText("Checking…")).toBeTruthy();
    act(() => vi.advanceTimersByTime(8_000));
    expect(within(popover).getByText("Couldn't check")).toBeTruthy();
    expect(
      within(popover).getByRole("button", { name: "Check again" }),
    ).toHaveProperty("disabled", false);
  } finally {
    vi.useRealTimers();
  }
});

test("each named account check times out if readiness stays unknown", async () => {
  const work = { id: "8a816453-4463-48ae-83da-3d2c52234f4a", name: "Work" };
  await open(
    one({
      id: "c1",
      title: "Work Chat",
      codex_account: work,
      context: contextSample,
    }),
    undefined,
    {
      wrapClient: (client) => ({
        ...client,
        trackCodexAccounts: async () => [],
      }),
    },
  );
  vi.useFakeTimers();
  fireEvent.click(button(/^Context window:/));
  const popover = within(screen.getByRole("dialog", { name: "Chat context" }));
  act(() => vi.advanceTimersByTime(8_000));
  fireEvent.click(popover.getByRole("button", { name: "Check again" }));
  await act(async () => {});
  expect(popover.getByText("Checking…")).toBeTruthy();
  act(() => vi.advanceTimersByTime(8_000));
  expect(popover.getByText("Couldn't check")).toBeTruthy();
  expect(popover.getByRole("button", { name: "Check again" })).toBeTruthy();
});

test("the header's Chat context names the guide it got and orders its action after the folder", async () => {
  await open(
    one({
      id: "c1",
      title: "Limiter",
      context: contextSample,
      workflow_guide: {
        document_id: "guide-1",
        title: "Everyday workflow",
        changed: false,
        available: true,
      },
      folder: {
        shared_with: [
          { id: "c9", title: "Alert on-call", retention: "active" },
        ],
      },
    }),
  );
  fireEvent.click(button(/^Context window:/));
  const panel = within(
    await screen.findByRole("dialog", { name: "Chat context" }),
  );
  const guide = panel.getByRole("region", { name: "Agent guide" });
  expect(within(guide).getByText("Everyday workflow")).toBeTruthy();
  expect(
    within(guide).getByText("Agent guide, sent with the first message."),
  ).toBeTruthy();
  expect(within(guide).queryByText(/^The guide changed since/)).toBeNull();
  expect(
    panel
      .getAllByRole("region")
      .map((region) => region.getAttribute("aria-label")),
  ).toEqual(["Folder", "Harness", "Agent guide"]);
  expect(
    panel
      .getAllByRole("button")
      .slice(-3)
      .map((row) => row.textContent),
  ).toEqual([
    expect.stringMatching(/^Open in /),
    "Open guide",
    "1 other Chat here",
  ]);
});

test("the context count explains a changed guide and opens its current Document", async () => {
  const current = {
    id: "guide-1",
    title: "Updated everyday workflow",
    body: "## Current rules",
    created_at: at,
    updated_at: at,
    trashed: false,
    role: { kind: "workflow_guide" },
  };
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "show_document":
        return current;
      case "document_version":
        return [at, false];
      case "workspace_instructions":
        return {
          active_guide_id: null,
          guides: [],
          trashed_guide: null,
          topics: [],
        };
      default:
        return [];
    }
  });
  await open(
    one({
      id: "c1",
      title: "Limiter",
      activity: "working",
      context: {
        used: 164_000,
        window: 200_000,
        categories: [],
        at: Date.now(),
      },
      workflow_guide: {
        document_id: current.id,
        title: "Everyday workflow",
        changed: true,
        available: true,
      },
    }),
  );
  fireEvent.click(button(/^Context window:/));
  const panel = await screen.findByRole("dialog", { name: "Chat context" });
  const guide = within(panel).getByRole("region", { name: "Agent guide" });
  expect(within(guide).getByText("Everyday workflow")).toBeTruthy();
  expect(
    within(guide).getByText(
      "The guide changed since. This Chat keeps the version it got; new Chats get the current one.",
    ),
  ).toBeTruthy();
  fireEvent.click(within(panel).getByRole("button", { name: "Open guide" }));
  const editor = await screen.findByRole("dialog", { name: "Agent guide" });
  expect(invoke).toHaveBeenCalledWith("show_document", { id: "guide-1" });
  expect(within(editor).getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    current.title,
  );
  expect(within(editor).getByText("Kept in Documents")).toBeTruthy();
  expect(screen.queryByRole("dialog", { name: "Chat context" })).toBeNull();
  fireEvent.keyDown(editor, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("textbox", { name: /Codex$/ }),
    ),
  );
});

test.each([
  {
    case: "no guide",
    guide: null,
    source: undefined,
    text: "No agent guide was active when this Chat started.",
  },
  {
    case: "a Project No guide override",
    guide: null,
    source: {
      kind: "project_none" as const,
      project_id: "p1",
      project_name: "Billing",
    },
    text: "No agent guide was sent (turned off for Billing).",
  },
  {
    case: "an unavailable guide",
    guide: {
      document_id: "guide-1",
      title: "Everyday workflow",
      changed: false,
      available: false,
    },
    source: undefined,
    text: "Everyday workflow",
  },
])(
  "the Chat context reports $case without an Open guide action",
  async ({ guide, source, text }) => {
    await open(
      one({
        id: "c1",
        title: "Limiter",
        context: contextSample,
        workflow_guide: guide,
        ...(source && { workflow_guide_source: source }),
      }),
    );
    fireEvent.click(button(/^Context window:/));
    const panel = within(
      await screen.findByRole("dialog", { name: "Chat context" }),
    );
    expect(
      within(panel.getByRole("region", { name: "Agent guide" })).getByText(
        text,
      ),
    ).toBeTruthy();
    expect(panel.queryByRole("button", { name: "Open guide" })).toBeNull();
  },
);

test("the Chat context labels a frozen Project agent guide with its Project", async () => {
  await open(
    one({
      id: "c1",
      title: "Limiter",
      context: contextSample,
      workflow_guide: {
        document_id: "guide-2",
        title: "Billing workflow",
        changed: false,
        available: true,
        project_id: "p1",
        project_name: "Billing",
      },
      workflow_guide_source: {
        kind: "project",
        project_id: "p1",
        project_name: "Billing",
      },
    }),
  );
  fireEvent.click(button(/^Context window:/));
  const panel = within(
    await screen.findByRole("dialog", { name: "Chat context" }),
  );
  const guide = within(panel.getByRole("region", { name: "Agent guide" }));
  expect(guide.getByText("Billing workflow")).toBeTruthy();
  expect(
    guide.getByText("Agent guide for Billing, sent with the first message."),
  ).toBeTruthy();
});

test("the context popover opens the other Chats here and the Project's tickets", async () => {
  const openProject = vi.fn();
  const client = await open(
    [
      ...one({
        id: "c1",
        title: "Limiter",
        context: contextSample,
        folder: {
          shared_with: [
            { id: "c2", title: "Alert on-call", retention: "active" },
          ],
          project: { id: "p1", title: "Web App" },
        },
      }),
      ...one({ id: "c2", title: "Alert on-call" }),
    ],
    undefined,
    { openProject },
  );
  void client;
  fireEvent.click(button(/^Context window:/));
  let popover = await screen.findByRole("dialog", { name: "Chat context" });
  fireEvent.click(
    within(popover).getByRole("button", { name: "Open tickets of Web App" }),
  );
  expect(openProject).toHaveBeenCalledWith("p1");
  popover = await screen.findByRole("dialog", { name: "Chat context" });
  // The other Chats show only when asked for.
  expect(
    within(popover).queryByRole("button", { name: "Alert on-call" }),
  ).toBeNull();
  fireEvent.click(
    within(popover).getByRole("button", { name: "1 other Chat here" }),
  );
  fireEvent.click(
    within(popover).getByRole("button", { name: "Alert on-call" }),
  );
  expect(
    await screen.findByRole("heading", { name: "Alert on-call" }),
  ).toBeTruthy();
});

test("the context popover holds the harness, folder, branch and the other Chats sharing the folder", async () => {
  vi.spyOn(navigator, "platform", "get").mockReturnValue("MacIntel");
  const user = userEvent.setup();
  const chat = chatState({
    id: "c1",
    title: "Limiter",
    harness: { permissions: "Uses your Codex settings." },
    folder: {
      shared_with: [{ id: "c9", title: "Alert on-call", retention: "active" }],
      branch: { kind: "branch", name: "rate-limit-logins" },
      project: { id: "p1", title: "Web App" },
    },
  });
  const client = createMockChatClient({ chats: [{ chat, items: [] }] });
  client.setHarnesses([
    {
      id: "codex",
      name: "Codex",
      status: "ready",
      version: "0.167.2",
      path: "/usr/local/bin/codex",
    },
  ]);
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <StatusLineRegion>
          <ChatContext chat={chat} />
        </StatusLineRegion>
      </ChatProvider>
    </ChatClientContext>,
  );
  const context = button(
    "Folder web-app, branch rate-limit-logins, Project Web App, used by 1 other Chat",
  );
  // Only the Project's letter tile and the folder: the rest is in the popover.
  expect(context.textContent).toBe("Wweb-app");
  fireEvent.click(context);
  const popover = await screen.findByRole("dialog", { name: "Chat context" });
  expect(await within(popover).findByText("Signed in")).toBeTruthy();
  expect(popover.textContent).toContain("0.167.2 · /usr/local/bin/codex");
  expect(popover.textContent).toContain("~/code/web-app");
  expect(popover.textContent).toContain("rate-limit-logins");
  expect(popover.textContent).toContain("1 other Chat here");
  expect(popover.textContent).toContain("Web App");
  // The harness's own settings sentence is #367's, not this popover's (#307).
  expect(popover.textContent).not.toContain("Uses your Codex settings.");
  await user.tab();
  expect(document.activeElement).toBe(
    within(popover).getByRole("button", { name: "Copy path" }),
  );
  await user.tab();
  expect(document.activeElement).toBe(
    within(popover).getByRole("button", { name: "Link a record" }),
  );
  await user.tab();
  expect(document.activeElement).toBe(
    within(popover).getByRole("button", { name: "Open in Finder" }),
  );
  await user.keyboard("{Enter}");
  await waitFor(() => expect(client.openedFiles).toEqual(["~/code/web-app"]));
  expect(document.activeElement).toBe(
    within(popover).getByRole("button", { name: "Open in Finder" }),
  );
});

test("after reopening the window the view says it is catching up while work continues", async () => {
  await open(
    one({
      id: "reopened",
      title: "Limiter",
      activity: "working",
      catching_up: true,
    }),
  );
  expect(working()).toBe("Catching up…");
  expect(button("Stop")).toBeTruthy();
});

test("while its session opens the working line says so and counts, then reads as working", async () => {
  const client = await open(
    one({ id: "c1", title: "Limiter", activity: "working", opening: "resume" }),
  );
  expect(working()).toBe("Resuming the Codex session…");
  act(() => client.patch("c1", { opening: "start" }));
  expect(working()).toBe("Starting Codex…");
  act(() =>
    client.patch("c1", {
      opening: null,
      doing: { label: "Working", since: new Date().toISOString() },
    }),
  );
  // Under a second there is no clock yet.
  expect(working()).toBe("Working…");
});

test.each([
  { id: "codex", name: "Codex", command: "codex login" },
  { id: "claude-code", name: "Claude Code", command: "claude /login" },
])(
  "New Chat guides installation and sign-in for missing $name and keeps the draft",
  async ({ id, name, command }) => {
    const client = await open([]);
    client.setHarnesses([
      {
        id,
        name,
        status: "not_installed",
        command,
        help_url: "https://example.com/install",
      },
    ]);
    client.nextFolder = "~/code/web-app";
    fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
    expect(
      await screen.findByRole("heading", { name: "What should we work on?" }),
    ).toBeTruthy();
    type("Draft the reset email", "Describe a task or ask a question");
    expect(await screen.findByText(`${name} isn't installed`)).toBeTruthy();
    expect(screen.getByText(command)).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toContain(
      `Install it, then run ${command} in a terminal and sign in, then check again.`,
    );
    expect(button("Install guide")).toBeTruthy();
    expect(button("Copy command")).toBeTruthy();
    expect(button("Start Chat")).toHaveProperty("disabled", true);
    const create = vi.spyOn(client, "createChat");
    fireEvent.click(button("Start Chat"));
    expect(create).not.toHaveBeenCalled();

    fireEvent.click(button("Check again"));
    expect(await screen.findByText(`${name} isn't installed`)).toBeTruthy();
    expect(button("Start Chat")).toHaveProperty("disabled", true);
    expect(composer("Describe a task or ask a question")).toHaveProperty(
      "value",
      "Draft the reset email",
    );

    client.setHarnesses([{ id, name, status: "ready" }]);
    fireEvent.click(button("Check again"));
    await waitFor(() =>
      expect(button("Start Chat")).toHaveProperty("disabled", false),
    );
    expect(composer("Describe a task or ask a question")).toHaveProperty(
      "value",
      "Draft the reset email",
    );
    fireEvent.click(button("Start Chat"));
    expect(
      await screen.findByRole("heading", { name: "Draft the reset email" }),
    ).toBeTruthy();
    // No Project or ticket was needed; ticketd keeps a folder for the Chat.
    expect((await client.openChat("chat-1")).chat.folder.managed).toBe(true);
  },
);

test("a first message that was not sent opens the Chat with the text, and New Chat starts over", async () => {
  const mock = createMockChatClient({
    chats: one({ id: "c1", title: "Left behind" }),
  });
  const asked: Parameters<typeof mock.createChat>[0][] = [];
  const outcomes: (() => Promise<{ chat_id: string; send_error?: string }>)[] =
    [
      // The Chat was made; its first message was not saved.
      async () => ({ chat_id: "c1", send_error: "storage failed" }),
      // Nothing is known to have been made.
      () => Promise.reject(new Error("bridge closed")),
      () => Promise.reject(new Error("bridge closed")),
      async () => ({ chat_id: "c1" }),
    ];
  const client = {
    ...mock,
    createChat: (input: Parameters<typeof mock.createChat>[0]) => {
      asked.push(input);
      const next = outcomes[asked.length - 1];
      return next ? next() : mock.createChat(input);
    },
  };
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  const newChat = async () => {
    fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
    await waitFor(() => expect(button("Start Chat")).toBeTruthy());
  };
  const describe = "Describe a task or ask a question";
  const send = async (text: string) => {
    type(text, describe);
    await waitFor(() =>
      expect(button("Start Chat")).toHaveProperty("disabled", false),
    );
    fireEvent.click(button("Start Chat"));
  };

  await newChat();
  await send("first try");
  // The Chat that exists is opened, with the unsent words ready to send there.
  await screen.findByRole("heading", { name: "Left behind" });
  expect(composer()).toHaveProperty("value", "first try");
  expect(screen.getByRole("alert").textContent).toContain("Storage failed.");

  // New Chat starts clean: a changed message is a new request, not a conflict.
  await newChat();
  expect(composer(describe)).toHaveProperty("value", "");
  await send("something else");
  await screen.findByText("Couldn't start the Chat.");
  expect(asked[1]?.command_id).not.toBe(asked[0]?.command_id);
  // Sending the very same request again repeats its id, so it finds what it made.
  expect(composer(describe)).toHaveProperty("value", "something else");
  fireEvent.click(button("Start Chat"));
  await waitFor(() => expect(asked).toHaveLength(3));
  expect(asked[2]?.command_id).toBe(asked[1]?.command_id);
  // Changing what is asked for makes it a new request.
  await screen.findByText("Couldn't start the Chat.");
  await send("something else entirely");
  await waitFor(() => expect(asked).toHaveLength(4));
  expect(asked[3]?.command_id).not.toBe(asked[2]?.command_id);
});

test.each([false, true])(
  "a first-message save failure carries picked files and a screenshot into the created Chat (retried: %s)",
  async (retry) => {
    const mock = createMockChatClient({
      chats: one({ id: "c1", title: "Recovered Chat" }),
    });
    const createChat = vi.fn(async () => ({
      chat_id: "c1",
      send_error: "storage failed",
    }));
    if (retry)
      createChat.mockRejectedValueOnce(new Error("The create reply was lost"));
    const send = vi.fn(async () => {});
    render(
      <ChatClientContext value={{ ...mock, createChat, send }}>
        <ChatProvider>
          <TestReads>
            <ChatsView />
          </TestReads>
        </ChatProvider>
      </ChatClientContext>,
    );
    fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
    const describe = "Describe a task or ask a question";
    const file = new File(["old bytes"], "details.txt", { type: "text/plain" });
    const wrongImage = new File(["plain text"], "wrong.png", {
      type: "image/png",
    });
    const screenshot = new File([screenshotBytes], "Screen.png", {
      type: "image/png",
    });
    fireEvent.change(screen.getByLabelText("Choose files to attach"), {
      target: { files: [file, wrongImage] },
    });
    fireEvent.paste(composer(describe), {
      clipboardData: { files: [screenshot] },
    });
    expect((await screen.findByRole("alert")).textContent).toMatch(
      /image or|GIF image/i,
    );
    fireEvent.click(button("Remove wrong.png"));
    await waitFor(() =>
      expect(button("Start Chat")).toHaveProperty("disabled", false),
    );
    fireEvent.click(button("Start Chat"));
    const captured = [
      { name: "details.txt", dataUrl: "data:text/plain;base64,b2xkIGJ5dGVz" },
      { name: "Screen.png", dataUrl: `data:image/png;base64,${png}` },
    ];
    expect(createChat).toHaveBeenCalledWith(
      expect.objectContaining({ message: "", attachments: captured }),
    );
    if (retry) {
      await screen.findByRole("button", { name: "Retry" });
      type("A later draft", describe);
      fireEvent.change(screen.getByLabelText("Choose files to attach"), {
        target: {
          files: [new File(["new"], "next.txt", { type: "text/plain" })],
        },
      });
      await waitFor(() =>
        expect(button("Start Chat")).toHaveProperty("disabled", false),
      );
      fireEvent.click(button("Retry"));
      expect(createChat.mock.calls[1]).toEqual(createChat.mock.calls[0]);
    }
    await screen.findByRole("heading", { name: "Recovered Chat" });
    expect(screen.getByRole("alert").textContent).toContain("Storage failed.");
    expect(button("Remove details.txt")).toBeTruthy();
    expect(screen.getByRole("img", { name: "Screen.png" })).toBeTruthy();

    fireEvent.click(button("New Chat"));
    expect(
      screen.queryByRole("button", { name: "Remove details.txt" }),
    ).toBeNull();
    expect(composer(describe)).toHaveProperty(
      "value",
      retry ? "A later draft" : "",
    );
    if (retry) expect(button("Remove next.txt")).toBeTruthy();
    expect(screen.queryByRole("img", { name: "Screen.png" })).toBeNull();
    fireEvent.click(screen.getByText("Recovered Chat"));
    await screen.findByRole("button", { name: "Remove details.txt" });
    type("Read the original file");
    await waitFor(() =>
      expect(button("Send")).toHaveProperty("disabled", false),
    );
    fireEvent.click(button("Send"));
    expect(send).toHaveBeenCalledWith(
      "c1",
      "Read the original file",
      [],
      captured,
    );
  },
);

test("New Chat says how the harness is signed in before the first message is sent", async () => {
  const client = createMockChatClient();
  client.setHarnesses([
    {
      id: "codex",
      name: "Codex",
      status: "not_subscription",
      message:
        "Codex 1.0 is signed in with an API key; Codex bills usage there.",
      command: "codex login",
    },
  ]);
  await open([], undefined, { wrapClient: () => client });
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  type("Draft the reset email", "Describe a task or ask a question");

  expect(
    await screen.findByText("Codex isn't using a subscription"),
  ).toBeTruthy();
  expect(screen.getByText(/Codex bills usage there\./)).toBeTruthy();
  // It is told, not blocked.
  expect(button("Start Chat")).toHaveProperty("disabled", false);

  client.setHarnesses([
    { id: "codex", name: "Codex", status: "sign_in_unknown" },
  ]);
  fireEvent.click(button("Check again"));
  expect(
    await screen.findByText("ticketd can't check Codex's sign-in"),
  ).toBeTruthy();
});

test("a signed-out Antigravity Chat shows one sign-in instruction and holds its input", async () => {
  const user = userEvent.setup();
  const client = await open(
    one({
      id: "c1",
      title: "Antigravity Chat",
      harness: { id: "antigravity", name: "Antigravity" },
      problem: {
        kind: "not_signed_in",
        command: "agy",
        message: "The credentials for this profile expired",
      },
      queue_paused: true,
      queue: [{ id: "q1", text: "Write the changelog" }],
    }),
  );
  const notice = screen.getByRole("alert");
  expect(
    notice.textContent?.match(/Antigravity isn't signed in/g),
  ).toHaveLength(1);
  expect(
    notice.textContent?.match(/Run agy in a terminal and sign in/g),
  ).toHaveLength(1);
  expect(notice.textContent).toContain(
    "The credentials for this profile expired.",
  );
  await user.click(
    within(notice).getByRole("button", { name: "Copy command" }),
  );
  expect(await navigator.clipboard.readText()).toBe("agy");
  await user.click(within(notice).getByRole("button", { name: "Check again" }));
  expect(
    within(screen.getByRole("list", { name: "Queued messages" })).getByText(
      "Write the changelog",
    ),
  ).toBeTruthy();
  expect(queueHead("Queued 1 · Paused")).toBeTruthy();
  expect((await client.openChat("c1")).chat.problem?.kind).toBe(
    "not_signed_in",
  );
});

test("a linked Project opens its ticket scope and can still be unlinked", async () => {
  const openProject = vi.fn();
  await open(one({ id: "c1", title: "Limiter" }), undefined, { openProject });
  await linkFromMenu();
  fireEvent.change(
    await screen.findByLabelText(
      "Search tickets, Documents, Plans and Projects by title or reference",
    ),
    { target: { value: "store" } },
  );
  fireEvent.click(await screen.findByRole("option", { name: /Storefront/ }));
  fireEvent.click(button(/^Details/));
  const details = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  const links = within(
    await within(details).findByRole("group", { name: "Linked records" }),
  );
  expect(await links.findByText("Storefront")).toBeTruthy();
  const row = links.getByRole("button", {
    name: "Open the Project Storefront",
  });
  fireEvent.click(row);
  expect(openProject).toHaveBeenCalledWith("p1");
  fireEvent.contextMenu(
    links.getByRole("button", { name: "Open the Project Storefront" }),
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "Remove link" }));
  await waitFor(() =>
    expect(
      within(details).queryByRole("button", {
        name: "Open the Project Storefront",
      }),
    ).toBeNull(),
  );
});

test("a late Chat link search cannot replace the current archived-only explanation", async () => {
  const client = await open(
    one({
      id: "c1",
      title: "Limiter",
      links: [{ kind: "project", id: "p1", title: "Storefront" }],
    }),
  );
  let resolveOlder!: (value: LinkedRecord[]) => void;
  const search = vi
    .spyOn(client, "searchRecords")
    .mockImplementation((query) => {
      if (query === "store")
        return new Promise((resolve) => {
          resolveOlder = resolve;
        });
      if (query === "archive")
        return Promise.resolve([
          { kind: "project", id: "old", title: "Old archive", archived: true },
        ]);
      return Promise.resolve([]);
    });
  await linkFromMenu();
  const field = screen.getByLabelText(
    "Search tickets, Documents, Plans and Projects by title or reference",
  );
  fireEvent.change(field, { target: { value: "store" } });
  await waitFor(() => expect(search).toHaveBeenCalledWith("store"));
  fireEvent.change(field, { target: { value: "archive" } });
  const hint =
    "Old archive is archived. Reactivate it on the Projects page to link it.";
  await screen.findByText(hint);
  expect(
    screen.queryByText("No record matches that name or reference."),
  ).toBeNull();
  await act(async () => {
    resolveOlder([{ kind: "project", id: "p1", title: "Storefront" }]);
  });
  expect(screen.getByText(hint)).toBeTruthy();
  expect(
    screen.queryByText("Everything with that name is already linked."),
  ).toBeNull();
});

test("a managed folder reads as the Scratch folder, and its popover says ticketd keeps it", async () => {
  const scratchChat = chatState({
    id: "c1",
    title: "Limiter",
    folder: {
      managed: true,
      name: "f4f684bc-abfa-4335-a59d-4700c27c520e",
      path: String.raw`\\?\C:\ws\workspace.sqlite3.chats\f4f684bc-abfa-4335-a59d-4700c27c520e`,
    },
  });
  await open([{ chat: scratchChat, items: [] }]);
  expect(screen.getByRole("list", { name: "Chats" }).textContent).not.toContain(
    "f4f684bc",
  );
  render(
    <ChatClientContext value={createMockChatClient({})}>
      <ChatProvider>
        <StatusLineRegion>
          <ChatContext chat={scratchChat} />
        </StatusLineRegion>
      </ChatProvider>
    </ChatClientContext>,
  );
  expect(button("Folder Scratch folder").textContent).toBe("Scratch folder");
  fireEvent.click(button("Folder Scratch folder"));
  const popover = await screen.findByRole("dialog", { name: "Chat context" });
  // LIVE2-6: the scratch path means nothing to read; Copy path still gives it.
  expect(popover.textContent).toContain("Kept by ticketd for this Chat");
  expect(popover.textContent).not.toContain("workspace.sqlite3");
  expect(
    within(popover).getByRole("button", { name: "Copy path" }),
  ).toBeTruthy();
  // The popover takes focus itself, not its first button.
  expect(document.activeElement).toBe(popover);
});

test("an incompatible harness notice keeps the full stop with the path", async () => {
  const client = await open([]);
  const path = "/opt/tools/a/very/long/folder/for/the/codex/executable/codex";
  client.setHarnesses([
    {
      id: "codex",
      name: "Codex",
      status: "incompatible",
      path,
      message: `Found Codex 0.1.0 at \`${path}\`. ticketd needs Codex 0.163.0 or newer.`,
    },
  ]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  const sentence = await screen.findByText(/ticketd needs Codex 0\.163\.0/);
  const wrapper = sentence.querySelector(".notice-path");
  expect(wrapper?.textContent?.endsWith(".")).toBe(true);
  expect(wrapper?.nextSibling?.textContent?.startsWith(".")).toBe(false);
});

test("the link picker lists recent records before a name is typed", async () => {
  await open(one({ id: "c1", title: "Limiter" }));
  await linkFromMenu();
  const recent = await screen.findByRole("group", { name: "Recent" });
  expect(
    within(recent).getByRole("option", { name: /Storefront/ }),
  ).toBeTruthy();
  expect(
    screen.queryByText("Type part of a name or a reference to find it."),
  ).toBeNull();
});

test("New Chat picks harness, model and effort in one composer picker and starts with them", async () => {
  localStorage.clear();
  const client = await open([]);
  client.setHarnesses([
    { id: "claude-code", name: "Claude Code", status: "ready" },
    {
      id: "codex",
      name: "Codex",
      status: "not_signed_in",
      command: "codex login",
    },
    { id: "fixture-harness", name: "Fixture Harness", status: "ready" },
  ]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  // No radios: the harness is the picker's, beside Send.
  const trigger = await screen.findByRole("button", {
    name: "Claude Code, model Opus 5.5",
  });
  expect(screen.queryByRole("radiogroup", { name: "Harness" })).toBeNull();
  fireEvent.click(trigger);
  const tabs = await screen.findByRole("tablist", { name: "Harness" });
  // A harness that isn't ready is dimmed with its word.
  expect(
    within(tabs).getByRole("tab", { name: /Codex.*Not signed in/ }),
  ).toBeTruthy();
  expect(
    within(tabs).getByRole("tab", { name: "Fixture Harness" }),
  ).toBeTruthy();
  fireEvent.click(await screen.findByRole("radio", { name: /^Sonnet 5/ }));
  fireEvent.keyDown(screen.getByRole("slider", { name: "Effort" }), {
    key: "End",
  });
  expect(
    screen.getByRole("button", {
      name: "Claude Code, model Sonnet 5, effort High",
    }),
  ).toBeTruthy();
  // Permissions names the mode it starts in.
  expect(button("Permissions: Ask before edits")).toBeTruthy();
  type("Add a limiter", "Describe a task or ask a question");
  fireEvent.click(button("Start Chat"));

  await waitFor(() =>
    expect(client.created.at(-1)).toMatchObject({
      harness_id: "claude-code",
      model: "sonnet",
      effort: "high",
      permission: "default",
    }),
  );
});

test("New Chat picks a named Codex account while System login is signed out", async () => {
  localStorage.clear();
  const work = { id: "8a816453-4463-48ae-83da-3d2c52234f4a", name: "Work" };
  const personal = {
    id: "1b108625-037a-4124-9c68-20d3eb109bd0",
    name: "Personal",
  };
  let snapSeq = 0;
  let pushSnapshot:
    Parameters<NonNullable<ChatClient["onHarnessSnapshot"]>>[0] | undefined;
  const emptyCatalog = {
    options: null,
    error: null,
    stale: false,
    version: null,
  };
  const client = await open([], undefined, {
    wrapClient: (client) => ({
      ...client,
      codexAccounts: async () => [work, personal],
      onHarnessSnapshot: (listener) => {
        pushSnapshot = listener;
        return () => {};
      },
    }),
  });
  rememberHarness("codex");
  vi.spyOn(client, "codexAccounts").mockResolvedValue([work, personal]);
  client.setHarnesses([
    { id: "codex", name: "Codex", status: "not_signed_in" },
  ]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  const picker = await screen.findByRole("button", {
    name: "Account: System login",
  });
  fireEvent.keyDown(picker, { key: "ArrowDown" });
  const system = await screen.findByRole("menuitemradio", {
    name: "System login",
    description: /Default.*Not signed in/,
  });
  expect(system.getAttribute("aria-checked")).toBe("true");
  expect(within(system).getByText("Default").getAttribute("data-slot")).toBe(
    "badge",
  );
  expect(
    await screen.findByRole("menuitemradio", { name: "Personal" }),
  ).toBeTruthy();
  const keyboard = userEvent.setup();
  await keyboard.keyboard("w{Enter}");
  const workPicker = await screen.findByRole("button", {
    name: "Account: Work",
  });
  await waitFor(() => expect(document.activeElement).toBe(workPicker));
  expect(button("Force refresh")).toBeTruthy();
  type("Use the Work profile", "Describe a task or ask a question");
  act(() => {
    pushSnapshot?.({
      seq: ++snapSeq,
      target_seq: snapSeq,
      harness_id: "claude-code",
      status: {
        id: "claude-code",
        name: "Claude Code",
        status: "ready",
        usable: true,
      },
      usage: null,
      catalog: emptyCatalog,
      paused: false,
      removed: false,
    });
    pushSnapshot?.({
      seq: ++snapSeq,
      target_seq: snapSeq,
      harness_id: "codex",
      status: null,
      usage: null,
      catalog: emptyCatalog,
      paused: false,
      removed: false,
    });
  });
  expect(screen.getByRole("button", { name: "Account: Work" })).toBeTruthy();
  expect((button("Start Chat") as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(button("Start Chat"));
  expect(client.created).toHaveLength(0);
  act(() =>
    pushSnapshot?.({
      seq: ++snapSeq,
      target_seq: snapSeq,
      harness_id: "codex",
      status: {
        id: "codex",
        name: "Codex",
        status: "not_signed_in",
        usable: false,
      },
      usage: null,
      catalog: emptyCatalog,
      paused: false,
      removed: false,
    }),
  );
  fireEvent.click(button("Start Chat"));
  await waitFor(() =>
    expect(client.created.at(-1)?.codex_account_id).toBe(work.id),
  );
  expect(await screen.findByText("Account: Work")).toBeTruthy();
});

test("New Chat reports named account readiness independently of System login", async () => {
  localStorage.clear();
  const work = { id: "8a816453-4463-48ae-83da-3d2c52234f4a", name: "Work" };
  const personal = {
    id: "1b108625-037a-4124-9c68-20d3eb109bd0",
    name: "Personal",
  };
  const client = await open([], undefined, {
    wrapClient: (client) => ({
      ...client,
      codexAccounts: async () => [work, personal],
      trackCodexAccounts: async (ids) =>
        ids.map((id) => ({
          account_id: id,
          harness_id: "codex",
          status: {
            id: "codex",
            name: "Codex",
            supports_usage: true,
            status: id === work.id ? "not_signed_in" : "ready",
            usable: id !== work.id,
          },
        })),
    }),
  });
  client.setHarnesses([{ id: "codex", name: "Codex", status: "ready" }]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Account: System login" }),
    { key: "ArrowDown" },
  );
  const workRow = await screen.findByRole("menuitemradio", { name: "Work" });
  const personalRow = await screen.findByRole("menuitemradio", {
    name: "Personal",
  });
  expect(await within(workRow).findByText("Not signed in")).toBeTruthy();
  expect(
    screen.getByRole("menuitemradio", {
      name: "Work",
      description: "Not signed in",
    }),
  ).toBe(workRow);
  expect(
    await within(personalRow).findByText("No current usage reading"),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("menuitem", { name: "View usage" }));
  const usage = await screen.findByRole("dialog", { name: "Codex usage" });
  fireEvent.click(within(usage).getByRole("button", { name: /Personal/ }));
  const details = await screen.findByRole("dialog", { name: "Personal usage" });
  expect(
    within(details).getByRole("button", { name: "Force refresh" }),
  ).toBeTruthy();
  await userEvent.setup().keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(button("Account: System login")).toBeTruthy();
});

test("New Chat offers the default account and leaves an existing Chat's account alone", async () => {
  localStorage.clear();
  const client = await open([]);
  const work = { id: "8a816453-4463-48ae-83da-3d2c52234f4a", name: "Work" };
  const personal = {
    id: "1b108625-037a-4124-9c68-20d3eb109bd0",
    name: "Personal",
  };
  vi.spyOn(client, "codexAccounts").mockResolvedValue([work, personal]);
  let currentDefault = work.id;
  vi.spyOn(client, "codexDefaultAccount").mockImplementation(
    async () => currentDefault,
  );
  client.setHarnesses([{ id: "codex", name: "Codex", status: "ready" }]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  await screen.findByRole("button", { name: "Account: Work" });
  type("Use Work", "Describe a task or ask a question");
  fireEvent.click(button("Start Chat"));
  await screen.findByText("Account: Work");
  currentDefault = personal.id;
  fireEvent.click(screen.getByRole("button", { name: "New Chat" }));
  await screen.findByRole("button", { name: "Account: Personal" });
  expect(client.created.at(-1)?.codex_account_id).toBe(work.id);
});

test("reopening the New Chat account picker refreshes its list and keeps an explicit selection", async () => {
  const work = { id: "8a816453-4463-48ae-83da-3d2c52234f4a", name: "Work" };
  const personal = {
    id: "1b108625-037a-4124-9c68-20d3eb109bd0",
    name: "Personal",
  };
  const client = await open([]);
  const catalog = vi.spyOn(client, "codexAccounts").mockResolvedValue([work]);
  client.setHarnesses([{ id: "codex", name: "Codex", status: "ready" }]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Account: System login" }),
    { key: "ArrowDown" },
  );
  fireEvent.click(await screen.findByRole("menuitemradio", { name: "Work" }));

  catalog.mockRejectedValue(
    new Error("Could not read the Codex accounts on this computer."),
  );
  fireEvent.keyDown(button("Account: Work"), { key: "ArrowDown" });
  const catalogAlert = await screen.findByText(/couldn.t list Codex accounts/i);
  expect(catalogAlert.closest('[role="alert"]')?.textContent).toContain(
    "Could not read the Codex accounts on this computer.",
  );
  expect(catalogAlert.closest('[role="alert"]')?.textContent).not.toContain(
    "Check the saved state",
  );
  await userEvent.setup().keyboard("{Escape}");

  catalog.mockResolvedValue([work, personal]);
  fireEvent.keyDown(button("Account: Work"), { key: "ArrowDown" });
  expect(
    await screen.findByRole("menuitemradio", { name: "Personal" }),
  ).toBeTruthy();
  expect(
    screen.getByRole("menuitemradio", { name: "Work", checked: true }),
  ).toBeTruthy();
  expect(screen.queryByText(/couldn.t list Codex accounts/i)).toBeNull();

  await userEvent.setup().keyboard("{Escape}");
  vi.spyOn(client, "pickFolder").mockRejectedValueOnce(
    new Error("Folder unavailable"),
  );
  fireEvent.keyDown(button("Scratch folder"), { key: "Enter" });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Choose a folder…" }),
  );
  await screen.findByText(/couldn.t choose the folder/i);

  catalog.mockResolvedValue([work]);
  fireEvent.keyDown(button("Account: Work"), { key: "ArrowDown" });
  await waitFor(() =>
    expect(
      screen.queryByRole("menuitemradio", { name: "Personal" }),
    ).toBeNull(),
  );
  expect(screen.getByText(/couldn.t choose the folder/i)).toBeTruthy();
});

test("New Chat hides the orphan Force refresh icon when no usage controls apply", async () => {
  const client = await open([]);
  rememberHarness("claude-code");
  client.setHarnesses([
    { id: "claude-code", name: "Claude Code", status: "not_installed" },
  ]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  await screen.findByText(/isn.t installed/i);
  expect(screen.queryByRole("button", { name: "Force refresh" })).toBeNull();
});

test("a ready named account offers Codex models when System login is signed out", async () => {
  const work = { id: "8a816453-4463-48ae-83da-3d2c52234f4a", name: "Work" };
  await open([], undefined, {
    wrapClient: (client) => ({
      ...client,
      codexAccounts: async () => [work],
      codexDefaultAccount: async () => work.id,
      harnesses: async () => [
        { id: "codex", name: "Codex", status: "not_signed_in", usable: false },
      ],
      trackCodexAccounts: async (ids) =>
        ids.map((account_id) => ({
          harness_id: "codex",
          account_id,
          status: { id: "codex", name: "Codex", status: "ready", usable: true },
        })),
    }),
  });
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Codex, model GPT-5.5 Codex, effort Medium",
    }),
  );
  expect(
    await screen.findByRole("radio", { name: /^GPT-5.5 Codex/ }),
  ).toBeTruthy();
});

test("a saved Chat recovers its original account and refocuses its draft", async () => {
  const user = userEvent.setup();
  const work = { id: "8a816453-4463-48ae-83da-3d2c52234f4a", name: "Work" };
  let ready = false;
  const signIn = vi.fn(async () => {
    ready = true;
    return "signed_in" as const;
  });
  await open(
    one(
      { id: "recovery", title: "Review the login flow", codex_account: work },
      [reply("read", "Prior response")],
    ),
    "Review the login flow",
    {
      wrapClient: (client) => ({
        ...client,
        codexAccountReady: async () => ready,
        signInToCodex: signIn,
      }),
    },
  );
  const draft = await screen.findByRole("textbox", { name: /message/i });
  fireEvent.change(draft, { target: { value: "Keep my next question" } });
  expect(await screen.findByText("Work needs sign-in")).toBeTruthy();
  expect(screen.getAllByText("Prior response").length).toBeGreaterThan(0);
  const noticeEl = screen.getByRole("alert");
  expect(noticeEl.className).not.toContain("ui-notice-callout");
  expect(
    noticeEl.querySelector('[data-slot="status-dot"][data-tone="attention"]'),
  ).not.toBeNull();
  const notice = within(noticeEl);
  const newChat = notice.getByRole("button", { name: "New Chat" });
  const signInAgain = notice.getByRole("button", { name: "Sign in again" });
  expect(
    noticeEl
      .querySelector('[data-slot="alert-actions-leading"]')
      ?.contains(newChat),
  ).toBe(true);
  expect(
    noticeEl
      .querySelector('[data-slot="alert-actions-trailing"]')
      ?.contains(signInAgain),
  ).toBe(true);
  expect(signInAgain.getAttribute("data-variant")).toBe("default");
  newChat.focus();
  await user.tab();
  expect(document.activeElement).toBe(signInAgain);
  await user.keyboard("{Enter}");
  await waitFor(() => expect(document.activeElement).toBe(draft));
  expect((draft as HTMLTextAreaElement).value).toBe("Keep my next question");
  expect(signIn).toHaveBeenCalledWith(
    expect.any(String),
    expect.any(Function),
    undefined,
    work.id,
  );
  expect(screen.queryByText("Work needs sign-in")).toBeNull();
});

test("saved Chat keeps account recovery and the draft blocked while readiness is invalidated for sign-in", async () => {
  const work = { id: "8a816453-4463-48ae-83da-3d2c52234f4a", name: "Work" };
  const outcome = deferred<"canceled">();
  let snapSeq = 0;
  let pushSnapshot:
    Parameters<NonNullable<ChatClient["onHarnessSnapshot"]>>[0] | undefined;
  const signedOut = {
    id: "codex",
    name: "Codex",
    status: "not_signed_in",
    usable: false,
  } as const;
  const cancel = vi.fn(async () => outcome.resolve("canceled"));
  await open(
    one({ id: "c1", title: "Work Chat", codex_account: work }),
    undefined,
    {
      wrapClient: (client) => ({
        ...client,
        onHarnessSnapshot: (listener) => {
          pushSnapshot = listener;
          return () => {};
        },
        trackCodexAccounts: async (ids) =>
          ids.map((account_id) => ({
            harness_id: "codex",
            account_id,
            status: signedOut,
          })),
        signInToCodex: (_attempt, progress) => {
          pushSnapshot?.({
            seq: ++snapSeq,
            target_seq: snapSeq,
            harness_id: "codex",
            account_id: work.id,
            status: null,
            usage: null,
            catalog: {
              options: null,
              error: null,
              stale: false,
              version: null,
            },
            paused: false,
            removed: false,
          });
          progress("browser_opened");
          return outcome.promise;
        },
        cancelCodexSignIn: cancel,
      }),
    },
  );
  type("Keep this draft");
  fireEvent.click(await screen.findByRole("button", { name: "Sign in again" }));
  expect(screen.getByText("Finish signing in in your browser.")).toBeTruthy();
  expect(button("Send")).toHaveProperty("disabled", true);
  fireEvent.click(button("Cancel sign-in"));
  await waitFor(() => expect(cancel).toHaveBeenCalled());
  await waitFor(() => expect(button("Send")).toHaveProperty("disabled", false));
  expect(composer()).toHaveProperty("value", "Keep this draft");
});

test("a restored Chat recovers its original Codex account and keeps the draft after a mismatch", async () => {
  const work = {
    id: "8a816453-4463-48ae-83da-3d2c52234f4a",
    name: "Work",
    can_restore: true,
  };
  let snapSeq = 0;
  let pushSnapshot:
    Parameters<NonNullable<ChatClient["onHarnessSnapshot"]>>[0] | undefined;
  const pending = deferred<"different_account">();
  const emptyCatalog = {
    options: null,
    error: null,
    stale: false,
    version: null,
  };
  const removed = {
    harness_id: "codex",
    account_id: work.id,
    status: null,
    removed: true,
  };
  const signIn = vi
    .fn<ChatClient["signInToCodex"]>()
    .mockImplementationOnce((_attempt, progress) => {
      pushSnapshot?.({
        seq: ++snapSeq,
        target_seq: snapSeq,
        ...removed,
        removed: false,
        usage: null,
        catalog: emptyCatalog,
        paused: false,
      });
      progress("browser_opened");
      return pending.promise;
    })
    .mockResolvedValueOnce("signed_in");
  const checkAgain = vi.fn(async () => {
    pushSnapshot?.({
      seq: ++snapSeq,
      target_seq: snapSeq,
      ...removed,
      removed: false,
      status: { id: "codex", name: "Codex", status: "ready", usable: true },
      usage: null,
      catalog: emptyCatalog,
      paused: false,
    });
  });
  await open(
    one({ id: "restored-chat", title: "Restored Chat", codex_account: work }),
    undefined,
    {
      wrapClient: (client) => ({
        ...client,
        onHarnessSnapshot: (listener) => {
          pushSnapshot = listener;
          return () => {};
        },
        trackCodexAccounts: async () => [removed],
        checkAgain,
        signInToCodex: signIn,
      }),
    },
  );
  type("Keep this draft");
  const restore = await screen.findByRole("button", {
    name: "Restore account",
  });
  expect(
    screen.getByText(
      /sign in with the original Codex account.*this Workspace/i,
    ),
  ).toBeTruthy();
  expect(
    within(screen.getByRole("alert")).getByRole("button", { name: "New Chat" }),
  ).toBeTruthy();
  fireEvent.click(restore);
  expect(signIn).toHaveBeenCalledWith(
    expect.any(String),
    expect.any(Function),
    undefined,
    work.id,
    "restored-chat",
  );
  expect(screen.getByText("Finish signing in in your browser.")).toBeTruthy();
  expect(button("Cancel sign-in")).toHaveProperty("disabled", false);
  expect(button("Send")).toHaveProperty("disabled", true);
  await act(async () => {
    pushSnapshot?.({
      seq: ++snapSeq,
      target_seq: snapSeq,
      ...removed,
      usage: null,
      catalog: emptyCatalog,
      paused: false,
    });
    pending.resolve("different_account");
  });
  expect(
    screen.getByText(/That sign-in used a different account/),
  ).toBeTruthy();
  expect(checkAgain).not.toHaveBeenCalled();
  expect(composer()).toHaveProperty("value", "Keep this draft");
  expect(button("Send")).toHaveProperty("disabled", true);
  fireEvent.click(button("Restore account"));
  await waitFor(() => expect(button("Send")).toHaveProperty("disabled", false));
  expect(checkAgain).toHaveBeenCalledWith("restored-chat");
  expect(composer()).toHaveProperty("value", "Keep this draft");
});

test.each(["New Chat", "saved Chat"])(
  "%s matches model usage using the provider's resolved ID",
  async (view) => {
    const harness = { id: "claude-code", name: "Claude Code" };
    const sonnet = {
      id: "sonnet",
      label: "Sonnet 5",
      resolved: "claude-sonnet-5",
      is_default: true,
      allowed: true,
    };
    const saved = one({
      id: "model-limit",
      title: "Review the changes",
      harness,
      settings: {
        model: {
          current: sonnet.id,
          options: [sonnet],
          changeable: true,
          applies_from: "next_turn",
        },
      },
    });
    const claudeStatus = {
      ...harness,
      status: "ready" as const,
      usable: true,
      supports_usage: true,
    };
    await open(view === "saved Chat" ? saved : [], undefined, {
      wrapClient: (client) => ({
        ...client,
        harnesses: async () => [claudeStatus],
        onHarnessSnapshot: () => () => {},
        harnessSnapshots: async () => [
          {
            seq: 1,
            target_seq: 1,
            harness_id: harness.id,
            status: claudeStatus,
            usage: {
              generation: 0,
              usage: {
                state: "reported",
                identity: "system-account",
                account: null,
                plan: null,
                read_at: Math.floor(Date.now() / 1000),
                windows: [
                  {
                    label: "Weekly",
                    scope: "account",
                    used_percent: 25,
                    resets_at: null,
                  },
                  {
                    label: "Sonnet",
                    scope: { model: sonnet.resolved },
                    used_percent: 100,
                    resets_at: null,
                  },
                ],
              },
            },
            catalog: {
              options: {
                harness_id: harness.id,
                models: [{ ...sonnet, efforts: [] }],
              },
              error: null,
              stale: false,
              version: null,
            },
            paused: false,
            removed: false,
          },
        ],
        harnessOptions: async () => ({
          harness_id: harness.id,
          models: [{ ...sonnet, efforts: [] }],
        }),
      }),
    });
    if (view === "New Chat") {
      fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
      await screen.findByRole("button", {
        name: "Claude Code, model Sonnet 5",
      });
      fireEvent.click(button("View usage for Claude Code"));
      const dialog = within(
        await screen.findByRole("dialog", { name: "Claude Code usage" }),
      );
      expect(await dialog.findByText("Reported limit reached")).toBeTruthy();
      expect(dialog.getByText("claude-sonnet-5")).toBeTruthy();
    } else {
      expect(
        await screen.findByText(
          /Reported limit reached · Sonnet \(claude-sonnet-5\)/,
        ),
      ).toBeTruthy();
    }
  },
);

test("New Chat shows why the Antigravity model check failed beside Default", async () => {
  localStorage.clear();
  const client = await open([]);
  const reason =
    "Antigravity's model check failed (exit status: 23). Run agy models in a terminal for details.";
  client.options.set("antigravity", {
    harness_id: "antigravity",
    models: [],
    unavailable: reason,
  });
  client.setHarnesses([
    { id: "antigravity", name: "Antigravity", status: "ready" },
  ]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  fireEvent.click(await screen.findByRole("button", { name: "Antigravity" }));

  const picker = await screen.findByRole("dialog", {
    name: "Harness and model",
  });
  expect(within(picker).getByText("Default")).toBeTruthy();
  expect(
    within(picker).getByText(`${reason} It will use its default model.`),
  ).toBeTruthy();
});

test("New Chat starts with the model and effort its picker shows, even when they were already selected", async () => {
  // LIVE-7: the picker showed Codex's listed default, and choosing the row that
  // was already checked changed nothing, so nothing was sent and Codex ran its
  // own configuration's model at Max.
  localStorage.clear();
  const client = await open([]);
  client.setHarnesses([{ id: "codex", name: "Codex", status: "ready" }]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  const trigger = await screen.findByRole("button", {
    name: "Codex, model GPT-5.5 Codex, effort Medium",
  });
  fireEvent.click(trigger);
  fireEvent.click(await screen.findByRole("radio", { name: /^GPT-5.5 Codex/ }));
  expect(
    screen
      .getByRole("slider", { name: "Effort" })
      .getAttribute("aria-valuetext"),
  ).toBe("Medium");
  type("Add a limiter", "Describe a task or ask a question");
  fireEvent.click(button("Start Chat"));

  await waitFor(() =>
    expect(client.created.at(-1)).toMatchObject({
      harness_id: "codex",
      model: "gpt-5.5-codex",
      effort: "medium",
    }),
  );
});

test("a sent message starts its turn at once: one Starting line, and the composer is already running", async () => {
  await open(
    one({ id: "c1", title: "Limiter" }, [
      {
        id: "u1",
        at,
        kind: "user",
        text: "Add a rate limiter",
        delivery: "sending",
      },
    ]),
  );
  // Before the host reports the turn, the view already shows it starting.
  expect(working()).toBe("Starting Codex…");
  expect(screen.queryByText("Sending…")).toBeNull();
  // Empty box during a live turn: named Stop waits in Queue's place until the host knows of the turn.
  noButton("Queue");
  expect(button("Stop")).toHaveProperty("disabled", true);
  type("next step", "Queue for Codex");
  expect(button("Queue")).toBeTruthy();
});

test("a Chat started in New Chat keeps its picks on the triggers until the session reports", async () => {
  localStorage.clear();
  const client = await open([]);
  client.setHarnesses([
    { id: "claude-code", name: "Claude Code", status: "ready" },
  ]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Claude Code, model Opus 5.5",
    }),
  );
  fireEvent.click(await screen.findByRole("radio", { name: /^Sonnet 5/ }));
  fireEvent.keyDown(screen.getByRole("slider", { name: "Effort" }), {
    key: "End",
  });
  type("Add a limiter", "Describe a task or ask a question");
  fireEvent.click(button("Start Chat"));

  // The mock's Chat has no session settings yet: the triggers show the start.
  await screen.findByRole("heading", { name: "Add a limiter" });
  expect(
    await screen.findByRole("button", {
      name: "Claude Code, model Sonnet 5, effort High",
    }),
  ).toBeTruthy();
  expect(button("Permissions: Ask before edits")).toBeTruthy();
});

test("the picker keeps the default and the latest models, moves between harnesses with arrows", async () => {
  localStorage.clear();
  const client = await open([]);
  const many = Array.from({ length: 9 }, (_, index) => ({
    id: `m${index}`,
    label: `Model ${index}`,
    description: `Model ${index} model.`,
    is_default: index === 0,
    allowed: true,
    efforts: [],
  }));
  client.options.set("codex", { harness_id: "codex", models: many });
  client.setHarnesses([
    { id: "claude-code", name: "Claude Code", status: "ready" },
    { id: "codex", name: "Codex", status: "ready" },
  ]);
  localStorage.setItem("ticketd.chat-harness", "codex");
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Codex, model Model 0" }),
  );
  expect(await screen.findAllByRole("radio", { name: /^Model / })).toHaveLength(
    6,
  );
  // A description that only repeats the name is dropped.
  expect(screen.queryByText("Model 1 model.")).toBeNull();
  fireEvent.click(button("More models (3)"));
  expect(screen.getAllByRole("radio", { name: /^Model / })).toHaveLength(9);

  const codex = screen.getByRole("tab", { name: "Codex" });
  codex.focus();
  fireEvent.keyDown(codex, { key: "ArrowUp" });
  const claude = screen.getByRole("tab", { name: "Claude Code" });
  expect(document.activeElement).toBe(claude);
  expect(claude.getAttribute("aria-selected")).toBe("true");
  expect(
    await screen.findByRole("button", { name: /^Claude Code, model Opus 5.5/ }),
  ).toBeTruthy();
  localStorage.clear();
});

test("LIVE2-4: only the harness's default is tagged Default, and only once", async () => {
  localStorage.clear();
  const client = await open([]);
  const row = (id: string, label: string, more = {}) => ({
    id,
    label,
    is_default: false,
    allowed: true,
    efforts: [],
    ...more,
  });
  client.options.set("claude-code", {
    harness_id: "claude-code",
    models: [
      row("default", "Default (recommended)", {
        is_default: true,
        description: "For your toughest challenges",
      }),
      row("fable", "fable", { runs_as: "Fable 5.2" }),
      row("opus", "Opus 5.5"),
    ],
  });
  client.setHarnesses([
    { id: "claude-code", name: "Claude Code", status: "ready" },
  ]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  fireEvent.click(await screen.findByRole("button", { name: "Claude Code" }));
  const radios = await screen.findAllByRole("radio", {
    name: /Default|Fable|Opus/,
  });
  expect(radios.map((radio) => radio.textContent)).toEqual([
    "Default",
    "Fable 5.2",
    "Opus 5.5",
  ]);
  localStorage.clear();
});

test("New Chat starts in the Project checkout chosen from the folder menu", async () => {
  const client = await open([]);
  const project = { id: "p1", title: "Storefront" };
  const checkout = String.raw`\\?\C:\Worktrees\storefront`;
  client.projectCheckouts = [
    { project, path: String.raw`\\?\C:\Projects\storefront` },
    { project, path: checkout },
  ];
  const browse = vi.spyOn(client, "pickFolder");
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  fireEvent.keyDown(button("Scratch folder"), { key: "Enter" });
  expect(
    await screen.findByRole("menuitem", {
      name: String.raw`Storefront C:\Projects\storefront`,
    }),
  ).toBeTruthy();
  fireEvent.click(
    screen.getByRole("menuitem", {
      name: String.raw`Storefront C:\Worktrees\storefront`,
    }),
  );
  expect(browse).not.toHaveBeenCalled();
  expect(button(String.raw`Folder: C:\Worktrees\storefront`)).toBeTruthy();

  type("Review the checkout", "Describe a task or ask a question");
  await waitFor(() =>
    expect(button("Start Chat")).toHaveProperty("disabled", false),
  );
  fireEvent.click(button("Start Chat"));
  await screen.findByRole("heading", { name: "Review the checkout" });
  const { chat } = await client.openChat("chat-1");
  expect(chat.folder.path).toBe(checkout);
});

test.each(["project folder", "system chooser"])(
  "New Chat remembers a %s without sending, until Scratch is picked",
  async (source) => {
    const client = await open([]);
    const folder = "/work/storefront";
    client.projectCheckouts = [
      { project: { id: "p1", title: "Storefront" }, path: folder },
    ];
    client.nextFolder = folder;

    fireEvent.keyDown(button("Scratch folder"), { key: "Enter" });
    fireEvent.click(
      await screen.findByRole("menuitem", {
        name:
          source === "project folder"
            ? "Storefront /work/storefront"
            : "Choose a folder…",
      }),
    );
    await screen.findByRole("button", { name: "Folder: /work/storefront" });

    cleanup();
    await open([]);
    const restored = await screen.findByRole("button", {
      name: "Folder: /work/storefront",
    });
    fireEvent.keyDown(restored, { key: "Enter" });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: /Scratch folder/ }),
    );

    cleanup();
    await open([]);
    expect(
      await screen.findByRole("button", { name: "Scratch folder" }),
    ).toBeTruthy();
  },
);

test("New Chat uses Scratch when the remembered folder is missing", async () => {
  localStorage.setItem("ticketd.chat-folder", "/work/missing");
  await open([], undefined, {
    wrapClient: (client) => {
      vi.spyOn(client, "folderFiles").mockRejectedValueOnce(
        new Error("Folder is missing"),
      );
      return client;
    },
  });
  await screen.findByText(/Remembered folder isn’t on this computer/);
  expect(button("Scratch folder")).toBeTruthy();
});

test("New Chat drops a picked worktree when the remembered folder check fails", async () => {
  const worktree = {
    id: "6a81f386-814a-42c4-82b6-5d99642eee1e",
    path: "/work/missing",
    branch: "try",
    ticket_id: null,
  };
  localStorage.setItem("ticketd.chat-folder", worktree.path);
  const inspection = deferred<FolderFile[]>();
  const client = await open([], undefined, {
    wrapClient: (client) => {
      vi.spyOn(client, "folderFiles").mockReturnValueOnce(inspection.promise);
      vi.spyOn(client, "worktreeFolders").mockResolvedValue([worktree]);
      return client;
    },
  });
  client.projectFolders.set("p1", "/work/storefront");
  const create = vi.spyOn(client, "createChat");
  openMenu("Folder: /work/missing");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "try /work/missing" }),
  );
  await act(async () => inspection.reject(new Error("Folder is missing")));
  await screen.findByText(/Remembered folder isn’t on this computer/);

  fireEvent.click(button("Link a record"));
  fireEvent.click(await screen.findByRole("option", { name: /Storefront/ }));
  await screen.findByRole("button", { name: "Folder: /work/storefront" });
  type("Review Storefront", "Describe a task or ask a question");
  await waitFor(() =>
    expect(button("Start Chat")).toHaveProperty("disabled", false),
  );
  fireEvent.click(button("Start Chat"));
  expect(create.mock.calls[0]?.[0].folder).toBe("/work/storefront");
  expect(create.mock.calls[0]?.[0].worktree_id).toBeUndefined();
  await screen.findByRole("heading", { name: "Review Storefront" });
});

test("New Chat keeps the displayed folder when a picker refresh reports a different path", async () => {
  const worktree = {
    id: "eba1b407-ff2f-4a7e-8dff-6053588f2726",
    path: "/work/checkout",
    branch: "try",
    ticket_id: null,
  };
  const refresh = deferred<WorktreeFolder[]>();
  const client = await open([], undefined, {
    wrapClient: (client) => {
      vi.spyOn(client, "worktreeFolders")
        .mockResolvedValueOnce([worktree])
        .mockReturnValue(refresh.promise);
      return client;
    },
  });
  const create = vi.spyOn(client, "createChat");
  await act(async () => {});
  openMenu("Scratch folder");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "try /work/checkout" }),
  );
  await act(async () =>
    refresh.resolve([{ ...worktree, path: "/work/moved" }]),
  );
  expect(button("Folder: /work/checkout")).toBeTruthy();

  type("Review my checkout", "Describe a task or ask a question");
  await waitFor(() =>
    expect(button("Start Chat")).toHaveProperty("disabled", false),
  );
  fireEvent.click(button("Start Chat"));
  expect(create.mock.calls[0]?.[0]).toMatchObject({
    folder: worktree.path,
    worktree_id: worktree.id,
  });
  await screen.findByRole("heading", { name: "Review my checkout" });
});

test("New Chat keeps the prompt until a browsed checkout is selected from Worktrees", async () => {
  const worktree = {
    id: "eba1b407-ff2f-4a7e-8dff-6053588f2726",
    path: "/work/checkout",
    branch: "ticketd/try",
    ticket_id: null,
  };
  const client = await open([], undefined, {
    wrapClient: (client) => {
      vi.spyOn(client, "worktreeFolders").mockRejectedValue(
        new Error("Couldn’t load worktrees"),
      );
      return client;
    },
  });
  client.nextFolder = worktree.path;
  const instruction =
    "Select this checkout from Worktrees, or choose another folder.";
  const create = vi
    .spyOn(client, "createChat")
    .mockRejectedValueOnce(
      new ChatError("worktree_selection_required", instruction),
    );
  const description = "Describe a task or ask a question";
  const prompt = "Review my checkout";

  openMenu("Scratch folder");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Choose a folder…" }),
  );
  await screen.findByRole("button", { name: `Folder: ${worktree.path}` });
  type(prompt, description);
  await waitFor(() =>
    expect(button("Start Chat")).toHaveProperty("disabled", false),
  );
  fireEvent.click(button("Start Chat"));

  const alert = await screen.findByRole("alert");
  expect(within(alert).getByText(instruction)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  expect(composer(description)).toHaveProperty("value", prompt);
  expect(create.mock.calls[0]?.[0].folder).toBe(worktree.path);
  expect(create.mock.calls[0]?.[0].worktree_id).toBeUndefined();

  vi.mocked(client.worktreeFolders).mockResolvedValue([worktree]);
  openMenu(`Folder: ${worktree.path}`);
  const worktrees = await screen.findByRole("group", { name: "Worktrees" });
  fireEvent.click(
    within(worktrees).getByRole("menuitem", {
      name: `${worktree.branch} ${worktree.path}`,
    }),
  );
  expect(screen.queryByRole("alert")).toBeNull();
  expect(composer(description)).toHaveProperty("value", prompt);
  fireEvent.click(button("Start Chat"));

  await screen.findByRole("heading", { name: prompt });
  expect(create.mock.calls[1]?.[0]).toMatchObject({
    folder: worktree.path,
    worktree_id: worktree.id,
    message: prompt,
  });
  expect(create.mock.calls[1]?.[0].command_id).not.toBe(
    create.mock.calls[0]?.[0].command_id,
  );
});

test("linking a Project with a folder in New Chat starts the Chat there", async () => {
  localStorage.clear();
  const client = await open([]);
  client.projectFolders.set("p1", "/work/storefront");
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  expect(button("Scratch folder")).toBeTruthy();
  fireEvent.click(button("Link a record"));
  // Recent records show before anything is typed.
  expect(await screen.findByRole("group", { name: "Recent" })).toBeTruthy();
  fireEvent.click(await screen.findByRole("option", { name: /Storefront/ }));
  expect(
    await screen.findByRole("button", { name: "Folder: /work/storefront" }),
  ).toBeTruthy();
});

test("New Chat keeps its Project link and removes it from mentions when the Project is archived", async () => {
  const project = { id: "p1", name: "Storefront", path: "", paths: [] };
  const client = createMockChatClient({
    records: [
      { kind: "project", id: project.id, title: project.name },
      { kind: "document", id: "d1", title: "Deployment notes" },
    ],
  });
  function Draft({ archived }: { archived: boolean }) {
    return (
      <ChatClientContext value={client}>
        <ChatProvider>
          <StatusLineRegion>
            <TestReads>
              <ChatsView projects={[{ ...project, archived }]} />
            </TestReads>
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    );
  }
  const { rerender } = render(<Draft archived={false} />);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  fireEvent.click(button("Link a record"));
  fireEvent.click(await screen.findByRole("option", { name: /Storefront/ }));
  type("", "Describe a task or ask a question");
  fireEvent.change(composer("Describe a task or ask a question"), {
    target: { value: "#", selectionStart: 1 },
  });
  expect(
    await screen.findByRole("option", { name: /Storefront/ }),
  ).toBeTruthy();

  rerender(<Draft archived />);
  await waitFor(() =>
    expect(screen.queryByRole("option", { name: /Storefront/ })).toBeNull(),
  );
  expect(button("Remove the link to the Project Storefront")).toBeTruthy();
  type("", "Describe a task or ask a question");
});

test("New Chat on Claude Code sends the shown default model and permission mode, untouched", async () => {
  localStorage.clear();
  const client = await open([]);
  client.setHarnesses([
    { id: "claude-code", name: "Claude Code", status: "ready" },
  ]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  await screen.findByRole("button", {
    name: "Claude Code, model Opus 5.5",
  });
  // The permission trigger names the mode, not "Default".
  expect(button("Permissions: Ask before edits")).toBeTruthy();
  type("Add a limiter", "Describe a task or ask a question");
  fireEvent.click(button("Start Chat"));

  await waitFor(() =>
    expect(client.created.at(-1)).toMatchObject({
      harness_id: "claude-code",
      model: "default",
      permission: "default",
    }),
  );
  // Its default model names no default effort: Claude Code's own applies.
  expect(client.created.at(-1)).not.toHaveProperty("effort");
});

test("New Chat starts on the first harness that can be used, not the one called ready", async () => {
  localStorage.clear();
  const client = await open([]);
  client.setHarnesses([
    { id: "claude-code", name: "Claude Code", status: "sign_in_unknown" },
    { id: "codex", name: "Codex", status: "ready" },
  ]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  expect(
    await screen.findByRole("button", { name: /^Claude Code, model/ }),
  ).toBeTruthy();
});

test("New Chat starts from the harness's last pick and switching harness shows its fix", async () => {
  localStorage.setItem(
    "ticketd.chat-picks",
    JSON.stringify({
      "claude-code": { model: "haiku", effort: null, permission: "plan" },
    }),
  );
  const client = await open([]);
  client.setHarnesses([
    { id: "claude-code", name: "Claude Code", status: "ready" },
    {
      id: "codex",
      name: "Codex",
      status: "not_signed_in",
      command: "codex login",
    },
  ]);
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  const trigger = await screen.findByRole("button", {
    name: "Claude Code, model Haiku 4.5",
  });
  expect(button("Permissions: Plan only")).toBeTruthy();
  fireEvent.click(trigger);
  fireEvent.click(
    within(await screen.findByRole("tablist", { name: "Harness" })).getByRole(
      "tab",
      { name: /Codex/ },
    ),
  );
  // Its notice holds the fix, once: in the picker while it is open.
  expect(
    await screen.findAllByRole("button", { name: "Copy command" }),
  ).toHaveLength(1);
  localStorage.clear();
});

const option = (id: string, label: string, is_default = false) => ({
  id,
  label,
  is_default,
  allowed: true,
});

test("a Chat's picker changes model on its own harness; a refusal is one dock line", async () => {
  const client = await open(
    one({
      id: "c1",
      title: "Limiter",
      harness: { id: "claude-code", name: "Claude Code" },
      settings: {
        model: {
          current: "opus",
          options: [
            option("opus", "Opus 5.5", true),
            option("sonnet", "Sonnet 5"),
          ],
          changeable: true,
          applies_from: "next_turn",
        },
        effort: {
          current: "high",
          options: [
            option("low", "Low"),
            option("medium", "Medium"),
            option("high", "High", true),
            option("max", "Max"),
          ],
          changeable: true,
          applies_from: "next_turn",
        },
        permission: {
          current: "accept_edits",
          options: [
            option("ask", "Ask before edits", true),
            option("accept_edits", "Accept edits"),
          ],
          changeable: true,
          applies_from: "next_turn",
        },
      },
    }),
  );
  const asked: string[] = [];
  client.changeSetting = async (_id, setting, value) => {
    asked.push(`${setting}=${value}`);
    return {
      value,
      state: "refused",
      reason: "it isn't available on your plan",
    };
  };
  const picker = "Claude Code, model Opus 5.5, effort High";
  // The effort's word stands beside its bars.
  expect(button(picker).textContent).toBe("Opus 5.5High");
  expect(button("Permissions: Accept edits").textContent).toBe("Accept edits");

  fireEvent.click(button(picker));
  expect(
    await screen.findByText("Applies from your next message."),
  ).toBeTruthy();
  // The rail leads to another Harness; search stays with this Chat's models.
  expect(await screen.findByRole("tablist", { name: "Harness" })).toBeTruthy();
  expect(screen.getByPlaceholderText("Search models…")).toBeTruthy();
  fireEvent.click(await screen.findByRole("radio", { name: /^Sonnet 5/ }));
  fireEvent.keyDown(document.activeElement ?? document.body, {
    key: "Escape",
  });
  expect(
    await screen.findByText(
      "Claude Code didn't switch to Sonnet 5: it isn't available on your plan.",
    ),
  ).toBeTruthy();
  // The value in effect stays on the trigger.
  expect(button(picker)).toBeTruthy();

  openMenu("Permissions: Accept edits");
  expect(await screen.findByText(/^This Chat only\./)).toBeTruthy();
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: /^Ask before edits/ }),
  );
  await waitFor(() =>
    expect(asked).toEqual(["model=sonnet", "permission=ask"]),
  );
});

test("Full access asks first in a Chat and shows on the trigger once in effect", async () => {
  const permission = (current: string): HarnessSetting => ({
    current,
    options: [
      { ...option("default", "Ask before edits", true), permission: "ask" },
      {
        ...option("bypassPermissions", "Full access"),
        description: "Runs tools and commands without asking",
        permission: "full_access",
      },
    ],
    changeable: true,
    applies_from: "next_request",
  });
  const client = await open(
    one({
      id: "c1",
      title: "Limiter",
      harness: { id: "claude-code", name: "Claude Code" },
      settings: { permission: permission("default") },
    }),
  );
  const asked: string[] = [];
  client.changeSetting = async (_id, setting, value) => {
    asked.push(`${setting}=${value}`);
    return { value, state: "applied" };
  };

  openMenu("Permissions: Ask before edits");
  const full = await screen.findByRole("menuitemradio", {
    name: /^Full access/,
  });
  // What it means is said where it is chosen.
  expect(full.textContent).toContain("Runs tools and commands without asking");
  fireEvent.click(full);
  const allow = await screen.findByRole("button", {
    name: "Allow full access",
  });
  expect(asked).toEqual([]);
  fireEvent.click(allow);
  await waitFor(() => expect(asked).toEqual(["permission=bypassPermissions"]));

  act(() =>
    client.patch("c1", {
      settings: { permission: permission("bypassPermissions") },
    }),
  );
  expect(
    await screen.findByRole("button", { name: "Permissions: Full access" }),
  ).toBeTruthy();
});

test("a follow-up queues while Full access is waiting for the next turn", async () => {
  const client = await open(
    one({
      id: "c1",
      title: "Limiter",
      activity: "working",
      settings: {
        permission: {
          current: "own",
          options: [
            option("own", "Codex settings", true),
            {
              ...option("full-access", "Full access"),
              permission: "full_access",
            },
          ],
          changeable: true,
          applies_from: "next_turn",
        },
      },
    }),
  );
  noButton("Queue");
  expect(button("Stop")).toBeTruthy();
  openMenu("Permissions: Codex settings");
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: "Full access" }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Allow full access" }),
  );
  noButton("Queue");
  expect(
    button("Permissions: Full access, applies on the next turn"),
  ).toBeTruthy();
  type("Continue with Full access", "Queue for Codex");
  expect(button("Queue")).toHaveProperty("disabled", false);
  fireEvent.keyDown(composer("Queue for Codex"), { key: "Enter" });

  const queue = await screen.findByRole("list", { name: "Queued messages" });
  expect(within(queue).getByText("Continue with Full access")).toBeTruthy();
  expect(within(queue).queryByRole("button", { name: "Send now" })).toBeNull();

  act(() => client.patch("c1", { activity: "idle" }));
  fireEvent.click(
    await within(queue).findByRole("button", { name: "Send now" }),
  );
  expect(
    await screen.findByRole("button", { name: "Permissions: Full access" }),
  ).toBeTruthy();
  noButton("Queue");
  expect(button("Stop")).toBeTruthy();
});

test("a refused change names its choice after the options go, and Stop clears it (#387 M16)", async () => {
  const client = await open(
    one({
      id: "c1",
      title: "Limiter",
      activity: "working",
      harness: { id: "claude-code", name: "Claude Code" },
      settings: {
        model: {
          current: "opus",
          options: [
            option("opus", "Opus 5.5", true),
            option("sonnet", "Sonnet 5"),
          ],
          changeable: true,
          applies_from: "next_turn",
        },
      },
    }),
  );
  client.changeSetting = async (_id, _setting, value) => ({
    value,
    state: "refused",
    reason: "An Automation is running this Chat.",
  });
  fireEvent.click(button("Claude Code, model Opus 5.5"));
  fireEvent.click(await screen.findByRole("radio", { name: /^Sonnet 5/ }));
  fireEvent.keyDown(document.activeElement ?? document.body, {
    key: "Escape",
  });
  const line =
    "Claude Code didn't switch to Sonnet 5: An Automation is running this Chat.";
  expect(await screen.findByText(line)).toBeTruthy();
  // The session that listed the options closes: the line keeps the choice's name.
  act(() => client.patch("c1", { settings: null }));
  expect(await screen.findByText(line)).toBeTruthy();

  fireEvent.click(button("Stop"));
  await waitFor(() => expect(screen.queryByText(line)).toBeNull());
});

test("a change held for the turn's end shows the new value with a clock, never squeezing it", async () => {
  await open(
    one({
      id: "held",
      title: "Limiter",
      activity: "working",
      harness: { id: "codex", name: "Codex" },
      settings: {
        model: {
          current: "opus",
          options: [
            option("opus", "Opus 5.5", true),
            option("sonnet", "Sonnet 5"),
          ],
          changeable: true,
          applies_from: "next_request",
          change: { value: "sonnet", state: "held" },
        },
      },
    }),
  );
  const trigger = button("Codex, model Sonnet 5, from your next message");
  expect(trigger.textContent).toBe("Sonnet 5");
  expect(trigger.querySelector(".ui-spin")).toBeNull();
  // Marked by a clock, not by words beside the trigger (CH-19).
  expect(trigger.querySelector(".chat-control-held")).not.toBeNull();
  expect(screen.queryByText(/from your next message/i)).toBeNull();
  fireEvent.click(trigger);
  expect(
    await screen.findByText("Applies from your next message."),
  ).toBeTruthy();
  expect(screen.queryByText("From the next request")).toBeNull();
});

test("before its session reports, a Chat's picker shows its harness and says why there is no choice", async () => {
  // Not made in New Chat during this run, so no start of its own to show.
  await open(one({ id: "reopened", title: "Limiter" }));
  fireEvent.click(button("Codex"));
  expect(
    await screen.findByText(
      "Codex lists its models once the Chat's session starts.",
    ),
  ).toBeTruthy();
  noButton(/^Permissions/);
});

test("LIVE-4: a ticketd approval says what it does, names the Project, and shows the exact command on request", async () => {
  const exact = "/Users/me/ticketd/target/debug/ticketd project show p1";
  await open(
    one(
      {
        id: "c1",
        title: "Limiter",
        activity: "waiting",
        links: [{ kind: "project", id: "p1", title: "Storefront" }],
      },
      [
        {
          ...approval,
          title: "Codex wants to",
          subject: "ticketd project show p1",
          command: exact,
          ticketd: [
            {
              verb: "read",
              words: [{ text: "Project" }, { text: "p1", record: "project" }],
            },
          ],
        },
      ],
    ),
  );
  const request = screen.getByRole("group", {
    name: "Codex wants to read Project Storefront",
  });
  expect(request.textContent).not.toContain("/Users/me");
  fireEvent.click(within(request).getByRole("button", { name: "Command" }));
  const command = within(request).getByRole("region", { name: "Command text" });
  expect(command.textContent).toBe(exact);
  expect(command.tabIndex).toBe(0);
  expect(
    command.parentElement?.classList.contains("chat-approval-command"),
  ).toBe(true);
  expect(
    within(command.parentElement!).getByRole("button", {
      name: "Copy command",
    }),
  ).toBeTruthy();
});

test("MOTION-14: the list is one Tab stop; arrows move between rows and to a row's actions", async () => {
  await open([
    { chat: chatState({ id: "c1", title: "First" }) },
    { chat: chatState({ id: "c2", title: "Second" }) },
  ]);
  const rows = Array.from(document.querySelectorAll<HTMLElement>(".chat-row"));
  expect(rows.map((row) => row.tabIndex)).toEqual([0, -1]);
  expect(
    document.querySelector<HTMLElement>(".chat-row-more button")?.tabIndex,
  ).toBe(-1);
  rows[0]!.focus();
  fireEvent.keyDown(rows[0]!, { key: "ArrowDown" });
  expect(document.activeElement).toBe(rows[1]);
  fireEvent.keyDown(rows[1]!, { key: "ArrowRight" });
  expect(document.activeElement?.getAttribute("aria-label")).toBe(
    "Actions for Second",
  );
});

test("CH-12: Expand keeps New Chat's links and harness check, and the list stays mounted", async () => {
  localStorage.clear();
  const client = await open([]);
  client.projectFolders.set("p1", "/work/storefront");
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  fireEvent.click(button("Link a record"));
  fireEvent.click(await screen.findByRole("option", { name: /Storefront/ }));
  const linked = () =>
    screen.queryByRole("button", {
      name: "Remove the link to the Project Storefront",
    });
  const folder = () =>
    screen.queryByRole("button", { name: "Folder: /work/storefront" });
  await waitFor(() => expect(folder()).not.toBeNull());
  expect(linked()).not.toBeNull();
  const probes = vi.spyOn(client, "harnesses");
  const pane = document.querySelector(".chat-new");
  const list = document.querySelector(".chat-rows");
  fireEvent.click(button("Expand Chat"));
  // The same New Chat, not a remount: its links stay and no second check runs.
  expect(document.querySelector(".chat-new")).toBe(pane);
  expect(linked()).not.toBeNull();
  expect(folder()).not.toBeNull();
  expect(probes).not.toHaveBeenCalled();
  expect(
    document.querySelector(".chats-workspace")?.getAttribute("data-single"),
  ).toBe("detail");
  fireEvent.click(button("Show beside the list"));
  expect(document.querySelector(".chat-new")).toBe(pane);
  expect(document.querySelector(".chat-rows")).toBe(list);
  expect(linked()).not.toBeNull();
});

test("the notice, the request and the message box are one tray with unified waiting card headers and numbered options", async () => {
  const client = await open(
    one(
      {
        id: "c1",
        title: "Limiter",
        activity: "waiting",
        problem: { kind: "usage_limit", past: true },
      },
      [question],
    ),
  );
  const answer = vi.spyOn(client, "answer");
  const request = await screen.findByRole("group", {
    name: /Redis is unreachable/,
  });
  const tray = request.closest<HTMLElement>(".chat-tray")!;
  expect(tray).not.toBeNull();
  expect(within(tray).getByText(/^It didn't say when it resets/)).toBeTruthy();
  const box = within(tray).getByLabelText(/^Answer/);
  // Usage limits and questions share the amber dot first line.
  expect(
    within(tray)
      .getByRole("alert")
      .querySelector('[data-slot="status-dot"][data-tone="attention"]'),
  ).not.toBeNull();
  expect(
    request.querySelector('[data-slot="status-dot"][data-tone="attention"]'),
  ).not.toBeNull();
  expect(
    [...request.querySelectorAll(".chat-request-age")].some((el) =>
      /^Asked /.test(el.textContent?.trim() ?? ""),
    ),
  ).toBe(true);
  const option = within(tray).getByRole("button", { name: /^Fail open/ });
  expect(
    option.querySelector('[data-slot="button-key-hint"]')?.textContent,
  ).toBe("1");
  expect(option.getAttribute("aria-keyshortcuts")).toBe("1");
  const closed = within(tray).getByRole("button", { name: /^Fail closed/ });
  expect(
    closed.querySelector('[data-slot="button-key-hint"]')?.textContent,
  ).toBe("2");
  // Typing a digit in the message box never answers the waiting card.
  box.focus();
  fireEvent.keyDown(box, { key: "1" });
  expect(answer).not.toHaveBeenCalled();
  // Pressing a digit while the card itself has focus selects that choice.
  request.focus();
  fireEvent.keyDown(request, { key: "2" });
  await waitFor(() =>
    expect(answer).toHaveBeenCalledWith("c1", "q-1", { option_id: "closed" }),
  );
});

const workflowGuide = {
  id: "guide-1",
  title: "Everyday workflow",
  body: "## Ticket types",
  created_at: at,
  updated_at: at,
  trashed: false,
  role: { kind: "workflow_guide" },
};

const anotherWorkflowGuide = {
  id: "guide-2",
  title: "Revised workflow",
};

function mockWorkflowGuide(
  active: () => string | null = () => workflowGuide.id,
) {
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case "preview_chat_workflow_guide": {
        const guide = [workflowGuide, anotherWorkflowGuide].find(
          ({ id }) => id === active(),
        );
        return {
          guide: guide ? { id: guide.id, title: guide.title } : null,
          source: { kind: "workspace" },
          project: null,
          workspace_guide_title: guide?.title ?? null,
        };
      }
      case "workspace_instructions":
        return {
          active_guide_id: active(),
          guides: [workflowGuide, anotherWorkflowGuide].map(
            ({ id, title }) => ({ id, heading: title }),
          ),
          trashed_guide: null,
          topics: [],
        };
      case "show_document":
        return workflowGuide;
      case "document_version":
        return [at, false];
      default:
        return [];
    }
  });
}

test("New Chat shows its guide only while one is in use", async () => {
  const signal = fakeChangeSignal();
  let active: string | null = workflowGuide.id;
  mockWorkflowGuide(() => active);
  await open([], undefined, { signal });
  expect(
    await screen.findByRole("button", { name: "Guide: Everyday workflow" }),
  ).toBeTruthy();

  active = null;
  act(() => signal.change());
  await waitFor(() => noButton(/^Guide:/));
});

test.each([
  { next: null, destination: "the composer" },
  { next: anotherWorkflowGuide.id, destination: "the replacement guide chip" },
])(
  "New Chat returns focus to $destination when an open guide stops applying",
  async ({ next }) => {
    const signal = fakeChangeSignal();
    let active: string | null = workflowGuide.id;
    mockWorkflowGuide(() => active);
    await open([], undefined, { signal });
    const user = userEvent.setup();
    const trigger = await screen.findByRole("button", {
      name: "Guide: Everyday workflow",
    });
    trigger.focus();
    await user.keyboard("{Enter}");
    const popover = await screen.findByRole("dialog", {
      name: "Agent guide",
    });
    await user.tab();
    expect(document.activeElement).toBe(
      within(popover).getByRole("button", { name: "Open guide" }),
    );

    active = next;
    act(() => signal.change());
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const target = next
      ? await screen.findByRole("button", { name: "Guide: Revised workflow" })
      : composer("Describe a task or ask a question");
    await waitFor(() => expect(document.activeElement).toBe(target), {
      timeout: 2000,
    });
  },
);

test("New Chat opens the active guide over the draft and restores focus when it closes", async () => {
  mockWorkflowGuide();
  await open([], undefined, { openSettings: vi.fn() });
  const user = userEvent.setup();
  const trigger = await screen.findByRole("button", {
    name: "Guide: Everyday workflow",
  });
  const composerName = "Describe a task or ask a question";
  type("A draft to keep", composerName);
  expect(composer(composerName)).toHaveProperty("value", "A draft to keep");
  trigger.focus();
  await user.keyboard("{Enter}");
  const popover = await screen.findByRole("dialog", { name: "Agent guide" });
  expect(within(popover).getByText(workflowGuide.title)).toBeTruthy();
  expect(
    within(popover).getByText(
      "Agent guide, sent with your first message. It isn't shown in the Chat.",
    ),
  ).toBeTruthy();
  const instructions = within(popover).getByRole("button", {
    name: "Open Instructions",
  });
  const edit = within(popover).getByRole("button", { name: "Open guide" });
  await user.tab();
  expect(document.activeElement).toBe(instructions);
  await user.tab();
  expect(document.activeElement).toBe(edit);
  await user.keyboard("{Enter}");
  const editor = await screen.findByRole("dialog", { name: "Agent guide" });
  expect(invoke).toHaveBeenCalledWith("show_document", {
    id: workflowGuide.id,
  });
  expect(within(editor).getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    workflowGuide.title,
  );
  expect(within(editor).getByText("Active agent guide")).toBeTruthy();
  expect(within(editor).getByText("Kept in Documents")).toBeTruthy();
  await user.keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await waitFor(() => expect(document.activeElement).toBe(trigger));
  expect(composer(composerName)).toHaveProperty("value", "A draft to keep");
});

test("the New Chat guide popover opens Instructions in Settings", async () => {
  mockWorkflowGuide();
  const openSettings = vi.fn();
  await open([], undefined, { openSettings });
  const trigger = await screen.findByRole("button", {
    name: "Guide: Everyday workflow",
  });
  const user = userEvent.setup();
  await user.click(trigger);
  await user.keyboard("{Escape}");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await waitFor(() => expect(document.activeElement).toBe(trigger));

  await user.click(trigger);
  await user.click(
    await screen.findByRole("button", { name: "Open Instructions" }),
  );
  expect(openSettings).toHaveBeenCalledWith("instructions");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

test("with no Chat open the detail pane is New Chat, and the pencil keeps its draft", async () => {
  await open(one({ id: "c1", title: "Limiter" }));
  openMenu("Chat actions");
  fireEvent.click(await screen.findByRole("menuitem", { name: "Close Chat" }));
  expect(
    await screen.findByRole("heading", { name: "What should we work on?" }),
  ).toBeTruthy();
  // Resting, it has nothing to close and leaves focus on the closed Chat's row.
  noButton("Close New Chat");
  expect(document.activeElement).toBe(button(/^Limiter/));
  type("Draft the reset email", "Describe a task or ask a question");
  fireEvent.click(button("New Chat"));
  const box = composer("Describe a task or ask a question");
  expect(box).toHaveProperty("value", "Draft the reset email");
  await waitFor(() => expect(document.activeElement).toBe(box));
});

/** A turn's step, as the host sends it; `state` makes it the one running. */
const stepItem = (
  id: string,
  step: Step,
  state: Step["state"] = "done",
): TranscriptItem =>
  inTurn({ id, at, kind: "steps", steps: [{ ...step, state }] });
const readLimiter: Step = {
  kind: "read",
  target: "src/auth/limiter.ts",
  targets: [{ text: "src/auth/limiter.ts" }],
};
const npmTest: Step = { kind: "run", target: "npm test", command: "npm test" };
const npmBuild: Step = {
  kind: "run",
  target: "npm run build",
  command: "npm run build",
};
const stretchRows = () =>
  Array.from(document.querySelectorAll<HTMLElement>(".chat-stretch-row")).map(
    (row) => row.textContent,
  );

test("a working Chat opens with its done stretches folded and the one in progress open", async () => {
  await open(
    one({ id: "stretch-open", title: "Limiter", activity: "working" }, [
      youSaid,
      turnTiming("active"),
      stepItem("s1", readLimiter),
      stepItem("s1-note", npmTest),
      inTurn(reply("n1", "Reading the limiter first.")),
      stepItem("s2", npmTest),
      stepItem("s2-note", npmBuild),
      inTurn(reply("n2", "The tests ran.")),
      stepItem("s3", { ...npmTest, target: "npm run lint" }, "running"),
    ]),
  );
  // The notes stay as lines of the story; each finished stretch is one row.
  expect(stretchRows()).toEqual([
    "Read 1 file and ran 1 command",
    "Ran 2 commands",
  ]);
  expect(
    button("Read 1 file and ran 1 command").getAttribute("aria-expanded"),
  ).toBe("false");
  expect(screen.queryByText("src/auth/limiter.ts")).toBeNull();
  // The stretch in progress shows its steps as they come, with no row of its own.
  expect(button("Running npm run lint")).toBeTruthy();
  // Only the turn is still going: no work line yet.
  noButton(/Worked/);
});

test("new running work keeps the earlier Step output open and focused", async () => {
  const chatId = "stretch-inspected";
  const client = await open(
    one({ id: chatId, title: "Limiter", activity: "working" }, [
      youSaid,
      turnTiming("active"),
      stepItem("read", readLimiter),
      stepItem("failed", failedRun, "failed"),
    ]),
  );
  fireEvent.click(button("Run npm run test:all, Failed"));
  const output = () =>
    screen.getByRole("region", { name: "Output of npm run test:all" });
  output().focus();

  act(() => client.push(chatId, stepItem("next", npmTest, "running")));

  expect(button("Running npm test")).toBeTruthy();
  expect(output().textContent).toContain("FAIL limiter.test.ts");
  expect(document.activeElement).toBe(output());
});

test("the inspected running Step keeps its output mounted when it finishes and the successor starts", async () => {
  const chatId = "active-inspection";
  const running: Step = {
    kind: "run",
    target: "npm run check:review",
    command: "npm run check:review",
    output: "Review output the person is reading",
  };
  const client = await open(
    one({ id: chatId, title: "Limiter", activity: "working" }, [
      youSaid,
      turnTiming("active"),
      stepItem("commit", {
        kind: "run",
        target: 'git commit -m "Add limiter"',
        output: "[fix/limiter b12c34d] Add limiter",
      }),
      stepItem("build", {
        ...npmTest,
        target: "npm run build",
        command: "npm run build",
      }),
      stepItem("lint", {
        ...npmTest,
        target: "npm run lint",
        command: "npm run lint",
      }),
      stepItem("review", running, "running"),
    ]),
  );
  const row = button("Running npm run check:review");
  row.focus();
  await userEvent.setup().keyboard("{Enter}");
  const output = screen.getByRole("region", {
    name: "Output of npm run check:review",
  });
  output.scrollTop = 150;
  output.focus();
  const resultsStayAbove = () => {
    const commit = conversation().getByRole("article", {
      name: "Commit b12c34d",
    });
    expect(
      commit.compareDocumentPosition(output) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  };
  resultsStayAbove();

  act(() => client.push(chatId, stepItem("review", running)));
  resultsStayAbove();
  expect(button("Ran npm run check:review")).toBe(row);
  expect(document.activeElement).toBe(output);

  act(() => client.push(chatId, stepItem("next", npmTest, "running")));
  expect(button("Running npm test")).toBeTruthy();
  expect(
    screen.getByRole("region", { name: "Output of npm run check:review" }),
  ).toBe(output);
  expect(document.activeElement).toBe(output);
  expect(output.scrollTop).toBe(150);
});

test("a settled Turn keeps the inspected Step and its scrolled output focused", async () => {
  const chatId = "settled-inspection";
  const client = await open(
    one({ id: chatId, title: "Limiter", activity: "working" }, [
      youSaid,
      turnTiming("active"),
      stepItem("build", { kind: "run", target: "npm run build" }),
      stepItem("lint", { kind: "run", target: "npm run lint" }),
      stepItem("test", { ...npmTest, output: "The test passed" }, "running"),
    ]),
  );
  const step = button("Running npm test");
  step.focus();
  await userEvent.setup().keyboard("{Enter}");
  const output = screen.getByRole("region", { name: "Output of npm test" });
  output.scrollTop = 150;
  output.focus();

  act(() => {
    client.push(
      chatId,
      stepItem("test", { ...npmTest, output: "The test passed" }),
    );
    client.push(chatId, inTurn(reply("final", "The limiter is ready.")));
    client.push(chatId, turnTiming("completed", "2026-11-10T10:00:30Z"));
  });

  expect(await screen.findByText("The limiter is ready.")).toBeTruthy();
  expect(button("Ran npm test")).toBe(step);
  expect(screen.getByRole("region", { name: "Output of npm test" })).toBe(
    output,
  );
  expect(document.activeElement).toBe(output);
  expect(output.scrollTop).toBe(150);
});

/** What the transcript's reader sees: the scroller is 600px tall, `place` is where a stretch sits. */
function watching() {
  const place = { top: 100, bottom: 200 };
  const rect = vi
    .spyOn(Element.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: Element) {
      const box = this.classList.contains("chat-scroll")
        ? { top: 0, bottom: 600 }
        : place;
      return {
        ...box,
        left: 0,
        right: 0,
        width: 0,
        height: 0,
        x: 0,
        y: 0,
      } as DOMRect;
    });
  const observers: { node: Element; run: (seen: boolean) => void }[] = [];
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      callback: IntersectionObserverCallback;
      constructor(callback: IntersectionObserverCallback) {
        this.callback = callback;
      }
      observe(node: Element) {
        observers.push({
          node,
          run: (seen) =>
            this.callback(
              [{ isIntersecting: seen } as IntersectionObserverEntry],
              this as unknown as IntersectionObserver,
            ),
        });
      }
      unobserve() {}
      disconnect() {}
    },
  );
  return {
    place,
    /** The view moves: what is watched is now out of it, or in it. */
    sees: (seen: boolean) =>
      act(() =>
        observers
          .filter((each) => each.node.classList.contains("chat-stretch"))
          .forEach((each) => each.run(seen)),
      ),
    done: () => {
      rect.mockRestore();
      vi.unstubAllGlobals();
    },
  };
}

test("a stretch that finishes in view stays open until it has left the view, then folds", async () => {
  const view = watching();
  try {
    const client = await open(
      one({ id: "stretch-held", title: "Limiter", activity: "working" }, [
        youSaid,
        turnTiming("active"),
        stepItem("build", npmBuild),
        stepItem("s1", npmTest, "running"),
      ]),
    );
    act(() => {
      client.push("stretch-held", stepItem("s1", npmTest));
      client.push("stretch-held", inTurn(reply("n1", "The tests ran.")));
    });
    // A note follows it, so it is done; but someone is looking at it.
    expect(button("Ran npm test")).toBeTruthy();
    expect(stretchRows()).toEqual([]);
    // It leaves the view: only now does it fold to its row.
    view.sees(false);
    expect(stretchRows()).toEqual(["Ran 2 commands"]);
    expect(screen.queryByRole("button", { name: "Ran npm test" })).toBeNull();
  } finally {
    view.done();
  }
});

test("a stretch that left the view keeps a focused step until focus moves on", async () => {
  const view = watching();
  try {
    const client = await open(
      one({ id: "stretch-focused", title: "Limiter", activity: "working" }, [
        youSaid,
        turnTiming("active"),
        stepItem("build", npmBuild),
        stepItem("s1", npmTest, "running"),
      ]),
    );
    await screen.findByRole("button", { name: "Running npm test" });
    act(() => {
      client.push("stretch-focused", stepItem("s1", npmTest));
      client.push("stretch-focused", inTurn(reply("n1", "The tests ran.")));
    });
    const step = button("Ran npm test");
    step.focus();
    expect(document.activeElement).toBe(step);
    // It leaves the view, but the keyboard is inside it: nothing is removed.
    view.place.top = 900;
    view.place.bottom = 1000;
    view.sees(false);
    expect(document.activeElement).toBe(step);
    expect(stretchRows()).toEqual([]);
    // Focus moves on: now it folds.
    act(() => step.blur());
    await waitFor(() => expect(stretchRows()).toEqual(["Ran 2 commands"]));
  } finally {
    view.done();
  }
});

test("focus leaving a stretch that has just scrolled back into view does not fold it", async () => {
  const view = watching();
  try {
    const client = await open(
      one({ id: "stretch-returned", title: "Limiter", activity: "working" }, [
        youSaid,
        turnTiming("active"),
        stepItem("build", npmBuild),
        stepItem("s1", npmTest, "running"),
      ]),
    );
    act(() => {
      client.push("stretch-returned", stepItem("s1", npmTest));
      client.push("stretch-returned", inTurn(reply("n1", "The tests ran.")));
    });
    const step = button("Ran npm test");
    step.focus();
    view.place.top = 900;
    view.place.bottom = 1000;
    view.sees(false);
    // It scrolls back under the reader, but the observer has not said so yet.
    view.place.top = 100;
    view.place.bottom = 200;
    act(() => step.blur());
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(stretchRows()).toEqual([]);
    expect(button("Ran npm test")).toBeTruthy();
  } finally {
    view.done();
  }
});

test("a stretch that finishes out of view folds at once", async () => {
  const view = watching();
  // Below the scroller's 600px: nobody is looking.
  view.place.top = 900;
  view.place.bottom = 1000;
  try {
    const client = await open(
      one({ id: "stretch-away", title: "Limiter", activity: "working" }, [
        youSaid,
        turnTiming("active"),
        stepItem("build", npmBuild),
        stepItem("s1", npmTest, "running"),
      ]),
    );
    act(() => {
      client.push("stretch-away", stepItem("s1", npmTest));
      client.push("stretch-away", inTurn(reply("n1", "The tests ran.")));
    });
    expect(stretchRows()).toEqual(["Ran 2 commands"]);
  } finally {
    view.done();
  }
});

test("a finished turn opens directly to its notes and steps at one level", async () => {
  await open(
    one({ id: "stretch-finished", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:02:13Z"),
      inTurn(reply("n1", "Reading the limiter first.")),
      stepItem("s1", readLimiter),
      stepItem("s2", npmTest),
      inTurn(reply("n2", "Checking the tests.")),
      stepItem("s3", { ...npmTest, target: "npm run lint" }, "failed"),
      inTurn(reply("r1", "The limiter is in.")),
    ]),
  );
  expect(screen.queryByText("Reading the limiter first.")).toBeNull();
  fireEvent.click(button("Read 1 file and ran 2 commands · 1 failed"));
  expect(conversation().getByText("Reading the limiter first.")).toBeTruthy();
  expect(conversation().getByText("Checking the tests.")).toBeTruthy();
  // Flat 1-level disclosure: no nested stretch rows inside Worked for ...
  expect(stretchRows()).toEqual([]);
  const body = screen.getByRole("group", {
    name: "Read 1 file and ran 2 commands · 1 failed",
  });
  expect(button("Ran npm test")).toBeTruthy();
  expect(button("Run npm run lint, Failed")).toBeTruthy();
  expect(
    within(body).getByRole("button", { name: "Open src/auth/limiter.ts" }),
  ).toBeTruthy();
});

test("a finished turn with no progress notes opens directly to its steps on one click", async () => {
  await open(
    one({ id: "stretch-single", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:30Z"),
      stepItem("s1", readLimiter),
      stepItem("s2", npmTest),
      inTurn(reply("r1", "The limiter is in.")),
    ]),
  );
  fireEvent.click(button("Read 1 file and ran 1 command"));
  expect(stretchRows()).toEqual([]);
  expect(button("Ran npm test")).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Open src/auth/limiter.ts" }),
  ).toBeTruthy();
});

test("a finished turn with an Explored row reveals it on one click and expands its files inline", async () => {
  await open(
    one({ id: "stretch-explored", title: "Limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:30Z"),
      inTurn(reply("n1", "Looking around first.")),
      inTurn({
        id: "s1",
        at,
        kind: "steps",
        steps: [
          { ...readLimiter, state: "done" },
          {
            kind: "search",
            target: "limit",
            targets: [{ text: "limit", scope: "src" }],
            state: "done",
          },
        ],
      }),
      inTurn(reply("r1", "The limiter is in.")),
    ]),
  );
  fireEvent.click(button("Explored 1 file · 1 search"));
  expect(stretchRows()).toEqual([]);
  const work = screen.getByRole("group", {
    name: "Explored 1 file · 1 search",
  });
  fireEvent.click(
    within(work).getByRole("button", { name: "Explored 1 file · 1 search" }),
  );
  // The files are right there; the same words are not said a second time.
  expect(button("Open src/auth/limiter.ts")).toBeTruthy();
  expect(screen.getAllByText("Explored 1 file · 1 search")).toHaveLength(1);
});

test("the stretches you open stay as you left them for the session", async () => {
  await open(
    one({ id: "stretch-toggled", title: "Limiter", activity: "working" }, [
      youSaid,
      turnTiming("active"),
      stepItem("s1", readLimiter),
      stepItem("build", npmBuild),
      inTurn(reply("n1", "Reading the limiter first.")),
      stepItem("s2", npmTest, "running"),
    ]),
  );
  fireEvent.click(button("Read 1 file and ran 1 command"));
  expect(
    button("Read 1 file and ran 1 command").getAttribute("aria-expanded"),
  ).toBe("true");
  // Away and back: the Chat's rows are drawn again, the toggles are kept.
  openMenu("Chat actions");
  fireEvent.click(await screen.findByRole("menuitem", { name: "Close Chat" }));
  fireEvent.click(await screen.findByRole("button", { name: /^Limiter/ }));
  await screen.findByRole("heading", { name: "Limiter" });
  expect(
    button("Read 1 file and ran 1 command").getAttribute("aria-expanded"),
  ).toBe("true");
  expect(
    screen.getByRole("button", { name: "Open src/auth/limiter.ts" }),
  ).toBeTruthy();
  // And closing one stays closed.
  fireEvent.click(button("Read 1 file and ran 1 command"));
  expect(
    button("Read 1 file and ran 1 command").getAttribute("aria-expanded"),
  ).toBe("false");
});

test("between steps, while words stream, the one live line says Writing", async () => {
  await open(
    one({ id: "writing", title: "Limiter", activity: "working" }, [
      youSaid,
      turnTiming("active"),
      stepItem("s1", npmTest),
      inTurn({
        id: "n1",
        at,
        kind: "response",
        text: "The tests ran, now",
        state: "streaming",
      }),
    ]),
  );
  expect(working()).toMatch(/^Writing/);
  // Its clock counts from when it appeared, not from the turn's start.
  expect(working()).not.toMatch(/for/);
  expect(document.querySelectorAll(".chat-scroll .ui-spin")).toHaveLength(1);
});

test("New Chat resolves the first-message guide again as Project links change", async () => {
  const openSettings = vi.fn();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "preview_chat_workflow_guide") {
      const linked =
        args &&
        "links" in args &&
        Array.isArray(args.links) &&
        args.links.some(
          (link: LinkRef) => link.kind === "project" && link.id === "p1",
        );
      return linked
        ? {
            guide: null,
            source: {
              kind: "project_none",
              project_id: "p1",
              project_name: "Storefront",
            },
            project: {
              id: "p1",
              name: "Storefront",
              matched_by: "linked_project",
            },
            workspace_guide_title: workflowGuide.title,
          }
        : {
            guide: { id: workflowGuide.id, title: workflowGuide.title },
            source: { kind: "workspace" },
            project: null,
            workspace_guide_title: workflowGuide.title,
          };
    }
    return [];
  });
  await open([], undefined, { openSettings });
  const user = userEvent.setup();
  await screen.findByRole("button", { name: "Guide: Everyday workflow" });
  await user.click(screen.getByRole("button", { name: "Link a record" }));
  await user.click(await screen.findByRole("option", { name: /Storefront/ }));
  await user.click(
    await screen.findByRole("button", { name: "Guide: None · Storefront" }),
  );
  const popover = await screen.findByRole("dialog", { name: "Agent guide" });
  expect(
    within(popover).getByText("Storefront · Matched by linked Project"),
  ).toBeTruthy();
  expect(
    within(popover).queryByRole("button", { name: "Open guide" }),
  ).toBeNull();
  await user.click(
    within(popover).getByRole("button", { name: "Project instructions" }),
  );
  expect(openSettings).toHaveBeenCalledWith("instructions", {
    projectId: "p1",
  });
  await user.click(screen.getByRole("button", { name: /Remove.*Storefront/ }));
  await screen.findByRole("button", { name: "Guide: Everyday workflow" });
});

test("searches linked ticket references and projects and filters visible Chats", async () => {
  await open([
    { chat: chatState({ id: "first", title: "Release notes" }) },
    {
      chat: chatState({
        id: "second",
        title: "Verify checkout",
        activity: "working",
        unseen: true,
        links: [
          {
            kind: "ticket",
            id: "t14",
            title: "First",
            reference: "T-14",
            status: "Todo",
          },
          {
            kind: "ticket",
            id: "t83",
            title: "Second",
            reference: "T-83",
            status: "Todo",
          },
          { kind: "project", id: "p1", title: "Storefront" },
        ],
      }),
    },
    { chat: chatState({ id: "third", title: "Storefront backlog" }) },
  ]);
  const list = within(screen.getByRole("list", { name: "Chats" }));
  const filter = button("Filter Chats");
  expect(filter.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("radiogroup", { name: "Filter Chats" })).toBeNull();
  const user = userEvent.setup();
  filter.focus();
  await user.keyboard("{Enter}");
  expect(filter.getAttribute("aria-expanded")).toBe("true");
  fireEvent.click(button("Search Chats"));
  const search = screen.getByRole("searchbox", { name: "Search Chats" });
  fireEvent.change(search, { target: { value: " t-83 " } });
  expect(list.getByRole("button", { name: /^Verify checkout/ }).tabIndex).toBe(
    0,
  );
  expect(list.queryByRole("button", { name: /^Release notes/ })).toBeNull();
  fireEvent.change(search, { target: { value: "storefront" } });
  expect(
    list.getByRole("button", { name: /^Storefront backlog/ }),
  ).toBeTruthy();
  expect(list.getByRole("button", { name: /^Verify checkout/ })).toBeTruthy();
  fireEvent.click(screen.getByRole("radio", { name: /^Active/ }));
  expect(
    list.queryByRole("button", { name: /^Storefront backlog/ }),
  ).toBeNull();
  fireEvent.click(screen.getByRole("radio", { name: /^Unread/ }));
  expect(list.getByRole("button", { name: /^Verify checkout/ })).toBeTruthy();
  fireEvent.change(search, { target: { value: "missing" } });
  expect(screen.getByText("No matching Chats")).toBeTruthy();
  fireEvent.click(button("Close search"));
  expect(screen.queryByRole("searchbox", { name: "Search Chats" })).toBeNull();
  expect(document.activeElement).toBe(button("Search Chats"));
  expect(list.getByRole("button", { name: /^Verify checkout/ })).toBeTruthy();
  expect(list.queryByRole("button", { name: /^Release notes/ })).toBeNull();
  const clear = button("Filter Chats");
  clear.focus();
  await user.keyboard("{Enter}");
  expect(clear.getAttribute("aria-expanded")).toBe("false");
  expect(document.activeElement).toBe(clear);
  expect(list.getByRole("button", { name: /^Release notes/ })).toBeTruthy();
});

test("pins a Chat above working Chats and removes the pin from its row menu", async () => {
  const user = userEvent.setup();
  const client = await open([
    { chat: chatState({ id: "main", title: "Release notes" }) },
    {
      chat: chatState({
        id: "working",
        title: "Verify checkout",
        activity: "working",
      }),
    },
  ]);
  const list = within(screen.getByRole("list", { name: "Chats" }));
  openMenu("Actions for Release notes");
  await user.click(screen.getByRole("menuitem", { name: "Pin Chat" }));
  await waitFor(() => {
    expect(list.getByText("Pinned")).toBeTruthy();
    expect(
      list.getAllByRole("button").find((row) => row.dataset.chatId)?.dataset
        .chatId,
    ).toBe("main");
  });
  expect((await client.openChat("main")).chat).toMatchObject({ pinned: true });
  openMenu("Actions for Release notes");
  await user.click(screen.getByRole("menuitem", { name: "Unpin Chat" }));
  await waitFor(() => expect(list.queryByText("Pinned")).toBeNull());
});

test("reorders queued messages from their rows without sending them", async () => {
  const client = await open(
    one({
      id: "c1",
      title: "Release notes",
      queue_paused: true,
      queue: [
        { id: "first", text: "First queued" },
        { id: "second", text: "Second queued" },
      ],
    }),
  );
  const queue = within(
    await screen.findByRole("list", { name: "Queued messages" }),
  );
  const [first, second] = queue.getAllByRole("listitem");
  expect(
    within(first!).getByRole("button", { name: "Move queued message up" }),
  ).toHaveProperty("disabled", true);
  fireEvent.click(
    within(second!).getByRole("button", { name: "Move queued message up" }),
  );
  await waitFor(() =>
    expect(queue.getAllByRole("listitem")[0]?.textContent).toContain(
      "Second queued",
    ),
  );
  expect((await client.openChat("c1")).chat.queue.map(({ id }) => id)).toEqual([
    "second",
    "first",
  ]);
  expect(queueHead("Queued 2 · Paused")).toBeTruthy();
  expect(document.activeElement).toBe(
    queue.getByRole("group", { name: "Second queued" }),
  );
});

test("keeps Find and linked records keyboard accessible in the compact header", async () => {
  vi.stubGlobal("matchMedia", (query: string) => ({
    matches: query === "(max-width: 560px)",
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  }));
  await open(
    one(
      {
        id: "c1",
        title: "Searchable Chat",
        links: [
          {
            kind: "ticket",
            id: "t14",
            reference: "T-14",
            title: "Show the remaining wait time",
            status: "Todo",
          },
          { kind: "document", id: "d1", title: "Login hardening spec" },
        ],
      },
      [reply("reply", "Search for this")],
    ),
  );

  const user = userEvent.setup();
  const actions = button("Chat actions");
  actions.focus();
  await user.keyboard("{Enter}");
  const findAction = await screen.findByRole("menuitem", {
    name: /Find in Chat/,
  });
  findAction.focus();
  await user.keyboard("{Enter}");
  const find = await screen.findByRole("searchbox", { name: "Find in Chat" });
  await waitFor(() => expect(document.activeElement).toBe(find));
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(actions);

  expect(button("Open T-14 Show the remaining wait time")).toBeTruthy();
  expect(button("Tabs")).toBeTruthy();
  const details = button(/^Details/);
  details.focus();
  await user.keyboard("{Enter}");
  const context = await screen.findByRole("button", { name: "Context" });
  if (context.getAttribute("aria-expanded") !== "true") {
    await user.click(context);
  }
  expect(
    await screen.findByRole("button", {
      name: /Open the Document Login hardening spec/,
    }),
  ).toBeTruthy();
});

test("Find matches visible ticket result text and the distinct folded history sentence", async () => {
  await open(
    one({ id: "ticket-receipt-find", title: "Review the limiter" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:30Z"),
      inTurn({
        id: "receipt",
        at,
        kind: "records",
        changes: [
          {
            kind: "status",
            reference: "T-QA406",
            title: "Review the pending limiter",
            from: "In progress",
            to: "In review",
          },
        ],
      }),
    ]),
  );

  openMenu("Chat actions");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /Find in Chat/ }),
  );
  const search = await screen.findByRole("searchbox", { name: "Find in Chat" });
  for (const text of [
    "T-QA406",
    "Review the pending limiter",
    "In progress → In review",
  ]) {
    fireEvent.change(search, { target: { value: text } });
    expect(screen.getByText("1 of 1")).toBeTruthy();
    expect(
      conversation().getByText(text).closest("[data-chat-active-match]"),
    ).toBeTruthy();
  }

  const sentence = "Moved T-QA406 to In review";
  fireEvent.change(search, { target: { value: sentence } });
  expect(screen.getByText("1 of 1")).toBeTruthy();
  expect(
    conversation()
      .getByRole("group", { name: "Changed T-QA406" })
      .querySelector("[data-chat-active-match]")?.textContent,
  ).toContain(sentence);
});

test("Find opens and marks the actual ticket title and update excerpt in mixed results", async () => {
  await open(
    one({ id: "mixed-result-find", title: "Review the queue" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:30Z"),
      inTurn({
        id: "mixed-receipt",
        at,
        kind: "records",
        changes: [
          {
            kind: "status",
            reference: "T-QA407",
            title: "Inspect the full backlog",
            from: "In progress",
            to: "In review",
          },
          {
            kind: "update",
            reference: "T-QA407",
            excerpt: "Queue settings verified",
          },
        ],
      }),
    ]),
  );

  openMenu("Chat actions");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /Find in Chat/ }),
  );
  const search = await screen.findByRole("searchbox", { name: "Find in Chat" });
  for (const text of ["Inspect the full backlog", "Queue settings verified"]) {
    fireEvent.change(search, { target: { value: text } });
    expect(screen.getByText("1 of 1")).toBeTruthy();
    expect(
      conversation().getByText(text).closest("[data-chat-active-match]"),
    ).toBeTruthy();
  }
});

test("Find includes a ticket result title as soon as its Workspace read appears", async () => {
  const ticket = deferred<unknown>();
  vi.mocked(invoke).mockImplementation((command) =>
    command === "show_ticket" ? ticket.promise : Promise.resolve(null),
  );
  await open(
    one({ id: "enriched-receipt-find", title: "Review the queue" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:30Z"),
      inTurn({
        id: "update-receipt",
        at,
        kind: "records",
        changes: [
          {
            kind: "update",
            reference: "T-QA409",
            excerpt: "Queue settings verified",
          },
        ],
      }),
    ]),
  );
  openMenu("Chat actions");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /Find in Chat/ }),
  );
  const search = await screen.findByRole("searchbox", { name: "Find in Chat" });
  const title = "Review the actual backlog";
  fireEvent.change(search, { target: { value: title } });
  expect(screen.getByText("No matches")).toBeTruthy();

  ticket.resolve({
    id: "ticket-409",
    reference: "T-QA409",
    title,
    status: "Todo",
    trashed: false,
    body: "",
    tags: [],
    project_id: null,
    plan_id: null,
    availability: null,
    parent: null,
    children: [],
    prerequisites: [],
  });
  const result = await conversation().findByText(title);
  expect(screen.getByText("1 of 1")).toBeTruthy();
  expect(result.closest("[data-chat-active-match]")).toBeTruthy();
});

test("finds folded Steps and messages, wraps with Enter and restores focus on Escape", async () => {
  await open(
    one({ id: "c1", title: "Searchable Chat", activity: "working" }, [
      {
        id: "start",
        at,
        kind: "user",
        text: "Read sample.txt",
        delivery: "delivered",
      },
      {
        id: "files",
        at,
        kind: "steps",
        steps: [
          npmBuild,
          {
            kind: "read",
            state: "done",
            target: "sample.txt",
            targets: [{ text: "sample.txt" }],
          },
        ],
      },
      reply("past-reply", "Found sample.txt"),
      {
        id: "new",
        at,
        kind: "user",
        text: "Try it again",
        delivery: "delivered",
      },
    ]),
  );
  const box = screen.getByRole("textbox");
  box.focus();
  fireEvent.keyDown(box, { key: "f", ctrlKey: true });
  const find = await screen.findByRole("searchbox", { name: "Find in Chat" });
  fireEvent.change(find, { target: { value: "sample.txt" } });
  expect(screen.getByText("1 of 3")).toBeTruthy();
  fireEvent.keyDown(find, { key: "Enter" });
  expect(screen.getByText("2 of 3")).toBeTruthy();
  expect(
    conversation().getByRole("button", { name: "Open sample.txt" }),
  ).toBeTruthy();
  fireEvent.keyDown(find, { key: "Enter", shiftKey: true });
  fireEvent.keyDown(find, { key: "Enter", shiftKey: true });
  expect(screen.getByText("3 of 3")).toBeTruthy();
  fireEvent.keyDown(find, { key: "Escape" });
  expect(screen.queryByRole("searchbox", { name: "Find in Chat" })).toBeNull();
  expect(document.activeElement).toBe(box);
  fireEvent.keyDown(box, { key: "Escape" });
  expect(button("Stop")).toBeTruthy();
});

test("Find opens a Step's hidden tool name and marks the name itself", async () => {
  const tool = "mcp__browser__snapshot";
  const chatId = "step-tool-find";
  const client = await open(
    one({ id: chatId, title: "Inspect a browser page" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:00:30Z"),
      inTurn({
        id: "tool",
        at,
        kind: "steps",
        steps: [
          npmBuild,
          {
            kind: "other",
            state: "done",
            target: tool,
            description: "Read the browser page",
          },
        ],
      }),
      inTurn(reply("reply", "Page inspected.")),
    ]),
  );

  openMenu("Chat actions");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /Find in Chat/ }),
  );
  const find = await screen.findByRole("searchbox", { name: "Find in Chat" });
  expect(conversation().queryByText(tool)).toBeNull();
  fireEvent.change(find, { target: { value: tool } });
  expect(screen.getByText("1 of 1")).toBeTruthy();
  const name = conversation().getByText(tool, { selector: "code" });
  expect(name.hasAttribute("data-chat-active-match")).toBe(true);

  fireEvent.change(find, { target: { value: "browser" } });
  expect(screen.getByText("1 of 1")).toBeTruthy();
  const step = conversation().getByRole("button", {
    name: "Read the browser page",
    expanded: false,
  });
  expect(step.hasAttribute("data-chat-active-match")).toBe(true);
  expect(conversation().queryByText(tool)).toBeNull();
  fireEvent.click(step);
  expect(conversation().getByText(tool, { selector: "code" })).toBeTruthy();

  fireEvent.change(find, { target: { value: tool } });
  expect(
    conversation().getByText(tool).hasAttribute("data-chat-active-match"),
  ).toBe(true);
  fireEvent.click(step);
  expect(conversation().queryByText(tool)).toBeNull();
  act(() => {
    client.push(chatId, {
      ...youSaid,
      id: "later-user",
      text: "Check the next page.",
    });
    client.push(chatId, {
      id: "later-reply",
      at,
      kind: "response",
      state: "streaming",
      text: "Checking the next page.",
    });
  });
  expect(
    await conversation().findByText("Checking the next page."),
  ).toBeTruthy();
  expect(screen.getByText("1 of 1")).toBeTruthy();
  expect(conversation().queryByText(tool)).toBeNull();
  fireEvent.click(step);
  await waitFor(() =>
    expect(
      conversation().getByText(tool).hasAttribute("data-chat-active-match"),
    ).toBe(true),
  );
  fireEvent.change(find, { target: { value: "browser" } });
  expect(conversation().getByText(tool, { selector: "code" })).toBeTruthy();
  expect(screen.getByText("1 of 1")).toBeTruthy();
});

test("finds and marks visible Step wording instead of tooltip-only path segments", async () => {
  const path = "/tooltip-only-prefix/more/nested/source/sample.txt";
  await open(
    one({ id: "c1", title: "Searchable Steps" }, [
      {
        id: "start",
        at,
        kind: "user",
        text: "Check the project",
        delivery: "delivered",
      },
      {
        id: "steps",
        at,
        kind: "steps",
        steps: [
          npmBuild,
          {
            kind: "search",
            state: "done",
            target: "sample",
            targets: [{ text: "sample", scope: path }],
            no_matches: true,
          },
        ],
      },
      reply("answer", "Checked the project"),
    ]),
  );
  openMenu("Chat actions");
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /Find in Chat/ }),
  );
  const find = await screen.findByRole("searchbox", { name: "Find in Chat" });
  fireEvent.change(find, { target: { value: "tooltip-only-prefix" } });
  expect(screen.getByText("No matches")).toBeTruthy();
  fireEvent.change(find, { target: { value: "sample.txt · No matches" } });
  expect(screen.getByText("1 of 1")).toBeTruthy();
  expect(
    conversation().getByText("No matches").closest("[data-chat-active-match]"),
  ).toBeTruthy();
});

test("preserves the conversation search side-by-side when a preview opens in the Tabs panel", async () => {
  await open(
    one({ id: "c1", title: "Searchable Chat" }, [
      {
        id: "start",
        at,
        kind: "user",
        text: "Read the release notes",
        delivery: "delivered",
        attachments: [
          { id: "release-notes", name: "notes.txt", media_type: "text/plain" },
        ],
      },
    ]),
    undefined,
    {
      wrapClient: (client) => ({
        ...client,
        attachmentPreview: async () => ({
          kind: "text",
          text: "The file's own contents",
        }),
      }),
    },
  );
  fireEvent.click(button("Search Chats"));
  fireEvent.keyDown(screen.getByRole("searchbox", { name: "Search Chats" }), {
    key: "f",
    ctrlKey: true,
  });
  expect(screen.queryByRole("searchbox", { name: "Find in Chat" })).toBeNull();
  fireEvent.keyDown(button("Chat actions"), { key: "Enter" });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /Find in Chat/ }),
  );
  const input = await screen.findByRole("searchbox", { name: "Find in Chat" });
  fireEvent.change(input, { target: { value: "release" } });
  expect(screen.getByText("1 of 1")).toBeTruthy();

  fireEvent.click(button("notes.txt"));
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  const preview = await within(panel).findByRole("region", {
    name: "notes.txt",
  });
  expect(screen.getByRole("searchbox", { name: "Find in Chat" })).toBeTruthy();
  await within(preview).findByText("The file's own contents");
  preview.focus();
  const user = userEvent.setup();
  await user.keyboard("{Control>}f{/Control}");
  const fileSearch = await within(panel).findByRole("textbox", {
    name: "Find in the text",
  });
  fireEvent.keyDown(fileSearch, { key: "Escape" });
  expect(
    within(panel).getByRole("tab", { name: "notes.txt", selected: true }),
  ).toBeTruthy();
  fireEvent.click(button("Tabs"));

  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  const search = screen.getByRole("searchbox", { name: "Find in Chat" });
  expect(search).toHaveProperty("value", "release");
  expect(screen.getByText("1 of 1")).toBeTruthy();
});

test("drops a screenshot from the transcript into the current draft", async () => {
  await open(one({ id: "c1", title: "Drop files here" }));
  const transcript = screen.getByLabelText("Conversation");
  const dataTransfer = {
    types: ["Files"],
    files: [
      new File([screenshotBytes], "capture.png", { type: "image/png" }),
      new File(["release notes"], "notes.txt", { type: "text/plain" }),
    ],
    dropEffect: "none",
  };
  fireEvent.dragOver(transcript, { dataTransfer });
  expect(screen.getByText("Drop files to attach")).toBeTruthy();
  fireEvent.drop(transcript, { dataTransfer });
  expect(await screen.findByRole("img", { name: "capture.png" })).toBeTruthy();
  expect(
    screen.getByRole("list", { name: "Message attachments" }).textContent,
  ).toContain("notes.txt");
  expect(screen.queryByText("Drop files to attach")).toBeNull();
  fireEvent.click(button("Remove capture.png"));
  expect(screen.queryByRole("img", { name: "capture.png" })).toBeNull();
});

test("folds the desktop Chat list to a rail without losing its search or the draft", async () => {
  await open(one({ id: "c1", title: "Release notes" }));
  fireEvent.click(button("Search Chats"));
  const search = screen.getByRole("searchbox", { name: "Search Chats" });
  fireEvent.change(search, { target: { value: "release" } });
  type("Keep this draft");
  fireEvent.click(button("Collapse Chat list"));
  const rail = button("Expand Chat list");
  expect(document.activeElement).toBe(rail);
  expect(composer()).toHaveProperty("value", "Keep this draft");
  fireEvent.click(rail);
  expect(document.activeElement).toBe(button("Collapse Chat list"));
  expect(search).toHaveProperty("value", "release");
});

test("opening a Chat shows its known title and a quiet centered spinner until it loads", async () => {
  const reading = deferred<ChatSnapshot>();
  const client = createMockChatClient({
    chats: one({ id: "c1", title: "Release checklist" }, [
      reply("r1", "Checklist ready."),
    ]),
  });
  const snapshot = await client.openChat("c1");
  vi.spyOn(client, "openChat").mockReturnValueOnce(reading.promise);

  render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <StatusLineRegion>
            <ChatsView projects={[]} />
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );

  fireEvent.click(
    await screen.findByRole("button", { name: /^Release checklist/ }),
  );

  expect(screen.getByRole("heading", { level: 2 }).textContent).toBe(
    "Release checklist",
  );
  const opening = screen.getByRole("status", { name: "Opening the Chat" });
  expect(opening.getAttribute("aria-busy")).toBe("true");
  expect(within(opening).getByText("Opening the Chat…")).toBeTruthy();
  expect(opening.querySelector(".ui-spin")).not.toBeNull();

  await act(async () => reading.resolve(snapshot));

  await waitFor(() =>
    expect(conversation().getByText("Checklist ready.")).toBeTruthy(),
  );
  expect(screen.queryByRole("status", { name: "Opening the Chat" })).toBeNull();
});

test("filters Chats by All, Needs you, Active, and Unread via segmented control", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c-approval",
          title: "Approval Chat",
          activity: "waiting",
        }),
        items: [approval],
        created_at: "2026-11-10T10:07:00Z",
      },
      {
        chat: chatState({
          id: "c-question",
          title: "Question Chat",
          activity: "waiting",
        }),
        items: [
          {
            id: "q-1",
            at,
            kind: "request",
            request: "question",
            title: "Choose option",
            subject: "Which strategy?",
            options: [{ id: "a", label: "Option A" }],
            free_text: false,
            state: "pending",
          },
        ],
        created_at: "2026-11-10T10:06:00Z",
      },
      {
        chat: chatState({
          id: "c-failed",
          title: "Failed Chat",
          activity: "failed",
          unseen: true,
        }),
        created_at: "2026-11-10T10:05:00Z",
      },
      {
        chat: chatState({
          id: "c-working",
          title: "Working Chat",
          activity: "working",
        }),
        created_at: "2026-11-10T10:04:00Z",
      },
      {
        chat: chatState({
          id: "c-monitoring",
          title: "Monitoring Chat",
          activity: "idle",
          background_tasks: [
            {
              id: "bg-1",
              native_id: "native-bg-1",
              kind: "command",
              title: "cargo test --workspace",
              state: "running",
              started_at: at,
              stoppable: true,
              output_available: true,
              output_source: "rpc",
            },
          ],
        }),
        created_at: "2026-11-10T10:03:00Z",
      },
      {
        chat: chatState({
          id: "c-unread",
          title: "Unread Done Chat",
          activity: "idle",
          unseen: true,
        }),
        items: [reply("r-unread", "Completed refactor.")],
        created_at: "2026-11-10T10:02:00Z",
      },
      {
        chat: chatState({
          id: "c-idle",
          title: "Settled Idle Chat",
          activity: "idle",
        }),
        items: [reply("r-idle", "All set.")],
        created_at: "2026-11-10T10:01:00Z",
      },
    ],
  });
  render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <StatusLineRegion>
            <ChatsView projects={[]} />
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );
  fireEvent.click(button("Filter Chats"));
  const filters = within(
    screen.getByRole("radiogroup", { name: "Filter Chats" }),
  );
  expect(
    filters.getAllByRole("radio").map((radio) => radio.textContent?.trim()),
  ).toEqual(["All", "Needs you", "Active", "Unread"]);
  expect(filters.queryByRole("radio", { name: /^Working/ })).toBeNull();

  const list = within(screen.getByRole("list", { name: "Chats" }));
  await list.findByRole("button", { name: /^Approval Chat/ });

  const visibleTitles = () =>
    list
      .getAllByRole("button")
      .filter((btn) => btn.dataset.chatId)
      .map(
        (btn) => btn.querySelector(".chat-row-title")?.firstChild?.textContent,
      );

  expect(visibleTitles()).toHaveLength(7);

  fireEvent.click(filters.getByRole("radio", { name: "Needs you" }));
  expect(visibleTitles()).toEqual([
    "Approval Chat",
    "Question Chat",
    "Failed Chat",
  ]);

  fireEvent.click(filters.getByRole("radio", { name: "Active" }));
  expect(visibleTitles()).toEqual([
    "Approval Chat",
    "Question Chat",
    "Working Chat",
    "Monitoring Chat",
  ]);

  fireEvent.click(filters.getByRole("radio", { name: "Unread" }));
  expect(visibleTitles()).toEqual(["Failed Chat", "Unread Done Chat"]);

  fireEvent.click(filters.getByRole("radio", { name: "All" }));
  expect(visibleTitles()).toHaveLength(7);
});

test("groups Pinned, Needs you, Working (including Monitoring), and Settled while excluding child sub-agents", async () => {
  const baseClient = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c-pinned",
          title: "Pinned Chat",
          pinned: true,
          activity: "working",
        }),
        created_at: "2026-11-10T10:06:00Z",
      },
      {
        chat: chatState({
          id: "c-approval",
          title: "Approval Chat",
          activity: "waiting",
        }),
        items: [approval],
        created_at: "2026-11-10T10:05:00Z",
      },
      {
        chat: chatState({
          id: "c-failed",
          title: "Failed Chat",
          activity: "failed",
          unseen: true,
        }),
        created_at: "2026-11-10T10:04:00Z",
      },
      {
        chat: chatState({
          id: "c-working",
          title: "Working Chat",
          activity: "working",
        }),
        created_at: "2026-11-10T10:03:00Z",
      },
      {
        chat: chatState({
          id: "c-monitoring",
          title: "Monitoring Chat",
          activity: "idle",
          background_tasks: [
            {
              id: "bg-mon",
              native_id: "native-bg-mon",
              kind: "command",
              title: "cargo test --workspace",
              state: "running",
              started_at: at,
              stoppable: true,
              output_available: true,
              output_source: "rpc",
            },
          ],
        }),
        created_at: "2026-11-10T10:02:00Z",
      },
      {
        chat: chatState({
          id: "c-settled",
          title: "Settled Chat",
          activity: "idle",
        }),
        items: [reply("r-1", "Done.")],
        created_at: "2026-11-10T10:01:00Z",
      },
    ],
  });
  const leakedChild = {
    ...(await baseClient.listChats("active"))[0]!,
    id: "c-subagent-leak",
    title: "Leaked sub-agent",
    sub_agent: {
      id: "sa-1",
      title: "Worker sub-agent",
      status: "running" as const,
    },
  };
  const client: ChatClient = {
    ...baseClient,
    listChats: async (scope) => {
      const rows = await baseClient.listChats(scope);
      return scope === "active" ? [...rows, leakedChild] : rows;
    },
  };

  render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <StatusLineRegion>
            <ChatsView projects={[]} />
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );

  const list = within(screen.getByRole("list", { name: "Chats" }));
  await list.findByRole("button", { name: /^Monitoring Chat/ });

  const entries = () =>
    [...screen.getByRole("list", { name: "Chats" }).children].map((item) => {
      const groupLabel = item.querySelector(
        ".chat-list-group-label",
      )?.textContent;
      if (groupLabel) {
        const count = item.querySelector('[data-slot="count"]')?.textContent;
        return `${groupLabel} (${count})`;
      }
      return (
        item.querySelector(".chat-row-title")?.firstChild?.textContent ??
        item.textContent
      );
    });

  expect(entries()).toEqual([
    "Pinned (1)",
    "Pinned Chat",
    "Needs you (2)",
    "Approval Chat",
    "Failed Chat",
    "Working (2)",
    "Working Chat",
    "Monitoring Chat",
    "Settled (1)",
    "Settled Chat",
  ]);
  expect(list.queryByText("Leaked sub-agent")).toBeNull();
  expect(list.queryByText("Not working")).toBeNull();
  expect(list.queryByText("Pinned Chats")).toBeNull();

  // Active includes Monitoring in Working, together with live Chats.
  fireEvent.click(button("Filter Chats"));
  fireEvent.click(screen.getByRole("radio", { name: "Active" }));
  expect(entries()).toEqual([
    "Pinned (1)",
    "Pinned Chat",
    "Needs you (1)",
    "Approval Chat",
    "Working (2)",
    "Working Chat",
    "Monitoring Chat",
  ]);
  expect(list.queryByText("Not working")).toBeNull();
  expect(list.queryByText("Settled")).toBeNull();

  // Needs you includes Chats with pending requests or unseen failures.
  fireEvent.click(screen.getByRole("radio", { name: "Needs you" }));
  expect(entries()).toEqual(["Needs you (2)", "Approval Chat", "Failed Chat"]);
});

test("row titles keep one weight; only rows that need the reader are marked for attention", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c-approval",
          title: "Approval Chat",
          activity: "waiting",
        }),
        items: [approval],
      },
      {
        chat: chatState({
          id: "c-unread",
          title: "Unread Chat",
          activity: "idle",
          unseen: true,
        }),
        items: [reply("r-1", "Done.")],
      },
      {
        chat: chatState({
          id: "c-working",
          title: "Working Chat",
          activity: "working",
        }),
      },
      {
        chat: chatState({
          id: "c-monitoring",
          title: "Monitoring Chat",
          activity: "idle",
          background_tasks: [
            {
              id: "bg-w",
              native_id: "native-bg-w",
              kind: "command",
              title: "npm run dev",
              state: "running",
              started_at: at,
              stoppable: true,
              output_available: true,
              output_source: "rpc",
            },
          ],
        }),
      },
      {
        chat: chatState({
          id: "c-settled",
          title: "Settled Chat",
          activity: "idle",
        }),
        items: [reply("r-2", "Complete.")],
      },
    ],
  });

  render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <StatusLineRegion>
            <ChatsView projects={[]} />
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );

  const list = within(screen.getByRole("list", { name: "Chats" }));
  const row = (name: string) =>
    list.getByRole("button", { name: new RegExp(`^${name}`) });

  await list.findByRole("button", { name: /^Approval Chat/ });

  expect(row("Approval Chat").hasAttribute("data-attention")).toBe(true);
  expect(row("Unread Chat").hasAttribute("data-attention")).toBe(true);
  expect(row("Working Chat").hasAttribute("data-attention")).toBe(false);
  expect(row("Monitoring Chat").hasAttribute("data-attention")).toBe(false);
  expect(row("Settled Chat").hasAttribute("data-attention")).toBe(false);

  // Selecting a calm Working row marks it active (aria-current="true") without flagging data-attention.
  fireEvent.click(row("Working Chat"));
  await screen.findByRole("heading", { name: "Working Chat" });
  expect(row("Working Chat").getAttribute("aria-current")).toBe("true");
  expect(row("Working Chat").hasAttribute("data-attention")).toBe(false);
  expect(row("Monitoring Chat").getAttribute("aria-current")).toBeNull();
  expect(row("Settled Chat").getAttribute("aria-current")).toBeNull();

  const chatsRolesCss = readFileSync(
    join(__dirname, "../../components/ui/surface-roles/chats-chats.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  expect(chatsRolesCss).toMatch(
    /\.chat-row-title\s*\{[^}]*font-weight:\s*500;/,
  );
});

test("272px Chats list, 48px collapsed rail, and < 780px single-pane stack with ReturnCrumb", async () => {
  const chatsViewSource = readFileSync(
    join(__dirname, "ChatsView.tsx"),
    "utf8",
  );
  expect(chatsViewSource).toMatch(/const STACK_MIN_WIDTH = 780;/);
  expect(chatsViewSource).toContain("const CHAT_LIST_DEFAULT_WIDTH = 272;");
  expect(chatsViewSource).toMatch(
    /<ResizablePanel\s+id="chat-list"\s+minSize=\{248\}\s+defaultSize=\{CHAT_LIST_DEFAULT_WIDTH\}/,
  );

  const chatsRolesCss = readFileSync(
    join(__dirname, "../../components/ui/surface-roles/chats-chats.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const chatsLayoutCss = readFileSync(
    join(__dirname, "chats.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");

  expect(chatsRolesCss).toMatch(
    /\.chat-pane,\s*\.chats-rail\s*\{[^}]*background:\s*var\(--surface\);/,
  );
  expect(chatsRolesCss).not.toMatch(/\.chat-list-filters\s*\{[^}]*box-shadow:/);
  expect(chatsRolesCss).not.toMatch(/\.chat-list-group\s*\{[^}]*box-shadow:/);
  expect(chatsRolesCss).toMatch(
    /\.chat-list-group:not\(:first-child\)::before\s*\{[^}]*background:\s*var\(--group-hairline\);/,
  );
  expect(chatsLayoutCss).toMatch(
    /\.chat-list-group\s*\{[^}]*padding:\s*8px 16px;/,
  );

  // Narrow (< 780px) stacks to single pane with ReturnCrumb.
  const narrowWidth = vi
    .spyOn(HTMLElement.prototype, "clientWidth", "get")
    .mockReturnValue(779);
  const client = createMockChatClient({
    chats: [{ chat: chatState({ id: "c1", title: "Narrow Chat" }) }],
  });
  const { unmount } = render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <StatusLineRegion>
            <ChatsView projects={[]} />
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );
  expect(
    document.querySelector(".chats-workspace")?.getAttribute("data-single"),
  ).toBe("list");
  const narrowRow = await screen.findByRole("button", { name: /^Narrow Chat/ });
  fireEvent.click(narrowRow);
  await screen.findByRole("heading", { name: "Narrow Chat" });
  expect(
    document.querySelector(".chats-workspace")?.getAttribute("data-single"),
  ).toBe("detail");
  const returnCrumb = screen.getByRole("button", { name: "Back to Chats" });
  expect(returnCrumb.closest('[data-slot="return-crumb"]')).toBeTruthy();
  fireEvent.click(returnCrumb);
  expect(
    document.querySelector(".chats-workspace")?.getAttribute("data-single"),
  ).toBe("list");
  expect(document.activeElement).toBe(narrowRow);
  unmount();
  narrowWidth.mockRestore();

  // Desktop (>= 780px) collapses to 48px rail (w-12) with 1px right seam (border-r).
  const wideWidth = vi
    .spyOn(HTMLElement.prototype, "clientWidth", "get")
    .mockReturnValue(1200);
  render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <StatusLineRegion>
            <ChatsView projects={[]} />
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Collapse Chat list" }),
  );
  const railEl = document.querySelector<HTMLElement>(".chats-rail");
  expect(railEl).toBeTruthy();
  expect(railEl?.className).toContain("w-12");
  expect(railEl?.className).toContain("border-r");
  wideWidth.mockRestore();
});

test("ChatsView reads single-scope lists through listChats without calling listAttentionChats", async () => {
  const client = createMockChatClient({
    chats: [
      { chat: chatState({ id: "c-active", title: "Active Chat" }) },
      {
        chat: chatState({
          id: "c-archived",
          title: "Archived Chat",
          retention: "archived",
        }),
      },
    ],
  });
  const listChats = vi.spyOn(client, "listChats");
  const listAttentionChats = vi.spyOn(client, "listAttentionChats");

  render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <StatusLineRegion>
            <ChatsView projects={[]} />
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );

  await screen.findByRole("button", { name: /^Active Chat/ });
  expect(listChats).toHaveBeenCalledWith("active");
  expect(listAttentionChats).not.toHaveBeenCalled();

  openMenu("Chats");
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: "Archived Chats" }),
  );
  await screen.findByRole("button", { name: /^Archived Chat/ });
  expect(listChats).toHaveBeenCalledWith("archived");
  expect(listAttentionChats).not.toHaveBeenCalled();
});

const agentChats = (chat_ids: string[], harness = "codex") => [
  {
    agent_id: "a-review",
    name: "Reviewer",
    harness,
    chat_ids,
    responsible_for: [],
  },
  {
    agent_id: "a-pay",
    name: "Payments",
    harness,
    chat_ids: ["c-working"],
    responsible_for: [],
  },
];
const requestChats = () =>
  [
    {
      chat: chatState({
        id: "c-approval",
        title: "Approval Chat",
        activity: "waiting",
      }),
      items: [approval],
      created_at: "2026-11-10T10:07:00Z",
    },
    {
      chat: chatState({
        id: "c-interrupted",
        title: "Interrupted Chat",
        activity: "interrupted",
      }),
      created_at: "2026-11-10T10:06:00Z",
    },
    {
      chat: chatState({
        id: "c-working",
        title: "Working Chat",
        activity: "working",
      }),
      created_at: "2026-11-10T10:05:00Z",
    },
  ] satisfies MockChat[];
const rowTitles = () =>
  [...document.querySelectorAll(".chat-row-title")].map((title) =>
    title.textContent?.replace(/, .*$/, ""),
  );

test("filters requests to one Agent, together with the status filters, from the keyboard", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "agent_chats"
      ? agentChats(["c-approval", "c-interrupted"])
      : null,
  );
  await open(requestChats());
  const user = userEvent.setup();

  await user.click(button("Filter Chats"));
  const picker = await screen.findByRole("button", { name: "Agent: All" });
  picker.focus();
  await user.keyboard("{Enter}");
  await user.click(
    await screen.findByRole("menuitemradio", { name: "Reviewer" }),
  );

  expect(rowTitles()).toEqual(["Approval Chat", "Interrupted Chat"]);
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Agent: Reviewer" }),
    ),
  );
  await user.click(screen.getByRole("radio", { name: "Needs you" }));
  expect(rowTitles()).toEqual(["Approval Chat"]);
});

test("says when the chosen Agent's Chat app cannot run on this computer", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "agent_chats"
      ? agentChats(["c-approval"], "claude_code")
      : null,
  );
  await open(requestChats(), undefined, {
    wrapClient: (client) => ({
      ...client,
      harnesses: async () => [
        {
          id: "claude_code",
          name: "Claude Code",
          status: "not_installed",
          usable: false,
        },
      ],
    }),
  });
  const user = userEvent.setup();

  await user.click(button("Filter Chats"));
  (await screen.findByRole("button", { name: "Agent: All" })).focus();
  await user.keyboard("{Enter}");
  await user.click(
    await screen.findByRole("menuitemradio", { name: "Reviewer" }),
  );

  expect(
    await screen.findByText(
      "Claude Code isn't available on this computer, so Reviewer can't run here.",
    ),
  ).toBeTruthy();
});

test("the Chat you answered keeps its row under Needs you until another is opened", async () => {
  await open(
    one({ id: "c1", title: "Limiter", activity: "waiting" }, [question]),
  );
  fireEvent.click(button("Filter Chats"));
  fireEvent.click(screen.getByRole("radio", { name: "Needs you" }));

  fireEvent.click(await screen.findByRole("button", { name: /^Fail open/ }));
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: /^Fail open/ })).toBeNull(),
  );

  const list = within(screen.getByRole("list", { name: "Chats" }));
  expect(list.getByRole("button", { name: /^Limiter/ })).toBeTruthy();
});

test.each([
  {
    name: "a failed Chat under All",
    activity: "failed" as const,
    filter: null,
    expectedWhileOpen: [
      "Needs you",
      "First failed",
      "Second failed",
      "Working",
      "Working Chat",
      "Settled",
      "Settled Chat",
    ],
    expectedAfterFilterSwitch: {
      filter: "Needs you",
      rows: ["Needs you", "Second failed"],
    },
  },
  {
    name: "a failed Chat under Needs you",
    activity: "failed" as const,
    filter: "Needs you",
    expectedWhileOpen: ["Needs you", "First failed", "Second failed"],
    expectedAfterFilterSwitch: {
      filter: "All",
      rows: [
        "Needs you",
        "Second failed",
        "Working",
        "Working Chat",
        "Settled",
        "First failed",
        "Settled Chat",
      ],
    },
  },
  {
    name: "a failed Chat under Unread",
    activity: "failed" as const,
    filter: "Unread",
    expectedWhileOpen: ["Needs you", "First failed", "Second failed"],
    expectedAfterFilterSwitch: {
      filter: "All",
      rows: [
        "Needs you",
        "Second failed",
        "Working",
        "Working Chat",
        "Settled",
        "First failed",
        "Settled Chat",
      ],
    },
  },
  {
    name: "an interrupted Chat under All",
    activity: "interrupted" as const,
    filter: null,
    expectedWhileOpen: [
      "Needs you",
      "First failed",
      "Second failed",
      "Working",
      "Working Chat",
      "Settled",
      "Settled Chat",
    ],
    expectedAfterFilterSwitch: {
      filter: "Needs you",
      rows: ["Needs you", "Second failed"],
    },
  },
])(
  "T-UB952: opening $name keeps it in its place until left",
  async ({
    activity,
    filter,
    expectedWhileOpen,
    expectedAfterFilterSwitch,
  }) => {
    const createClient = () =>
      createMockChatClient({
        chats: [
          {
            chat: chatState({
              id: "c-failed-1",
              title: "First failed",
              activity,
              unseen: true,
            }),
            created_at: "2026-11-10T08:00:00Z",
            updated_at: "2026-11-10T10:05:00Z",
          },
          {
            chat: chatState({
              id: "c-failed-2",
              title: "Second failed",
              activity: "failed",
              unseen: true,
            }),
            created_at: "2026-11-10T09:00:00Z",
            updated_at: "2026-11-10T10:04:00Z",
          },
          {
            chat: chatState({
              id: "c-working",
              title: "Working Chat",
              activity: "working",
            }),
            created_at: "2026-11-10T09:30:00Z",
            updated_at: "2026-11-10T10:06:00Z",
          },
          {
            chat: chatState({
              id: "c-settled",
              title: "Settled Chat",
              activity: "idle",
            }),
            items: [reply("r-1", "Done.")],
            created_at: "2026-11-10T09:00:00Z",
            updated_at: "2026-11-10T10:03:00Z",
          },
        ],
      });
    const mount = (client: ChatClient) =>
      render(
        <TestReads>
          <ChatClientContext value={client}>
            <ChatProvider>
              <StatusLineRegion>
                <ChatsView projects={[]} />
              </StatusLineRegion>
            </ChatProvider>
          </ChatClientContext>
        </TestReads>,
      );
    const placement = () =>
      [...screen.getByRole("list", { name: "Chats" }).children].map(
        (item) =>
          item.querySelector(".chat-list-group-label")?.textContent ??
          item.querySelector(".chat-row-title")?.firstChild?.textContent ??
          item.textContent,
      );
    const openAndWaitSeen = async (client: ChatClient) => {
      fireEvent.click(button("Filter Chats"));
      if (filter) fireEvent.click(screen.getByRole("radio", { name: filter }));
      const firstFailed = await screen.findByRole("button", {
        name: /^First failed/,
      });
      expect(placement()).toEqual(expectedWhileOpen);
      fireEvent.click(firstFailed);
      await screen.findByRole("heading", { name: "First failed" });
      await waitFor(async () => {
        const row = (await client.listChats("active")).find(
          (item) => item.id === "c-failed-1",
        );
        expect(row?.status.unseen).toBe(false);
        expect(row?.status.rank).toBe("idle");
      });
      expect(placement()).toEqual(expectedWhileOpen);
    };

    const firstClient = createClient();
    mount(firstClient);
    await openAndWaitSeen(firstClient);
    fireEvent.click(
      screen.getByRole("radio", { name: expectedAfterFilterSwitch.filter }),
    );
    expect(placement()).toEqual(expectedAfterFilterSwitch.rows);

    cleanup();

    const secondClient = createClient();
    mount(secondClient);
    await openAndWaitSeen(secondClient);
    fireEvent.click(screen.getByRole("button", { name: "New Chat" }));
    await waitFor(() =>
      expect(placement()).toEqual(
        filter
          ? ["Needs you", "Second failed"]
          : [
              "Needs you",
              "Second failed",
              "Working",
              "Working Chat",
              "Settled",
              "First failed",
              "Settled Chat",
            ],
      ),
    );
  },
);

test("T-UB952: opening another Chat releases the held failed Chat into Settled", async () => {
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "c-failed-1",
          title: "First failed",
          activity: "failed",
          unseen: true,
        }),
        created_at: "2026-11-10T08:00:00Z",
        updated_at: "2026-11-10T10:05:00Z",
      },
      {
        chat: chatState({
          id: "c-failed-2",
          title: "Second failed",
          activity: "failed",
          unseen: true,
        }),
        created_at: "2026-11-10T09:00:00Z",
        updated_at: "2026-11-10T10:04:00Z",
      },
      {
        chat: chatState({
          id: "c-settled",
          title: "Settled Chat",
          activity: "idle",
        }),
        items: [reply("r-1", "Done.")],
        created_at: "2026-11-10T09:00:00Z",
        updated_at: "2026-11-10T10:03:00Z",
      },
    ],
  });
  render(
    <TestReads>
      <ChatClientContext value={client}>
        <ChatProvider>
          <StatusLineRegion>
            <ChatsView projects={[]} />
          </StatusLineRegion>
        </ChatProvider>
      </ChatClientContext>
    </TestReads>,
  );
  const placement = () =>
    [...screen.getByRole("list", { name: "Chats" }).children].map(
      (item) =>
        item.querySelector(".chat-list-group-label")?.textContent ??
        item.querySelector(".chat-row-title")?.firstChild?.textContent ??
        item.textContent,
    );

  fireEvent.click(await screen.findByRole("button", { name: /^First failed/ }));
  await screen.findByRole("heading", { name: "First failed" });
  await waitFor(async () => {
    const row = (await client.listChats("active")).find(
      (item) => item.id === "c-failed-1",
    );
    expect(row?.status.unseen).toBe(false);
    expect(row?.status.rank).toBe("idle");
  });
  expect(placement()).toEqual([
    "Needs you",
    "First failed",
    "Second failed",
    "Settled",
    "Settled Chat",
  ]);

  fireEvent.click(screen.getByRole("button", { name: /^Settled Chat/ }));
  await screen.findByRole("heading", { name: "Settled Chat" });
  await waitFor(() =>
    expect(placement()).toEqual([
      "Needs you",
      "Second failed",
      "Settled",
      "First failed",
      "Settled Chat",
    ]),
  );
});

test("a lone completed browser Step keeps its words and reveals the original tool and result", async () => {
  await open(
    one({ id: "browser-step", title: "Checkout" }, [
      youSaid,
      turnTiming("completed", "2026-11-10T10:02:13Z"),
      inTurn({
        id: "browser-click",
        at,
        kind: "steps",
        steps: [
          {
            kind: "other",
            target: "playwright.browser_click",
            description: "Clicked Pay €98.00",
            state: "done",
            output: "Payment accepted",
          },
        ],
      }),
      inTurn(reply("r1", "Checkout succeeded.")),
    ]),
  );
  fireEvent.click(button("Clicked Pay €98.00"));
  expect(screen.getByText("playwright.browser_click")).toBeTruthy();
  expect(screen.getByText("Payment accepted")).toBeTruthy();
});

test("a Chats row shows current plan work and samples newer Step words after 15 seconds", async () => {
  const clock = vi.spyOn(performance, "now").mockReturnValue(1000);
  const chatId = "current-list-work";
  const plan: TranscriptItem = {
    id: "plan",
    at,
    turn_id: "t1",
    kind: "plan",
    state: "running",
    steps: [{ text: "Check checkout", status: "in_progress" }],
  };
  const client = await open(
    one({ id: chatId, title: "Checkout", activity: "working" }, [
      youSaid,
      turnTiming("active"),
      stepItem("previous", npmTest),
      stepItem("running", { ...npmTest, target: "npm run smoke" }, "running"),
      plan,
    ]),
  );
  const list = within(screen.getByRole("region", { name: "Chat list" }));
  expect(
    list.getByRole("button", { name: /Checkout.*Check checkout/ }),
  ).toBeTruthy();

  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  clock.mockReturnValue(4000);
  await act(async () => {
    client.push(chatId, {
      ...plan,
      steps: [{ text: "Check checkout", status: "completed" }],
    });
  });
  act(() => vi.advanceTimersByTime(11_999));
  expect(
    list.getByRole("button", { name: /Checkout.*Check checkout/ }),
  ).toBeTruthy();
  clock.mockReturnValue(16_000);
  await act(async () => vi.advanceTimersByTime(1));
  expect(
    list.getByRole("button", { name: /Checkout.*Running npm run smoke/ }),
  ).toBeTruthy();
});
