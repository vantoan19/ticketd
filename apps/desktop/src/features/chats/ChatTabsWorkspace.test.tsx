// @vitest-environment jsdom
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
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
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import {
  ChatClientContext,
  type TranscriptItem,
} from "@/features/chats/client";
import { newDesignTarget } from "@/features/artifacts/new-design/new-design-tab";
import { MainObjectTabsProvider } from "@/features/tabs/MainObjectTabsProvider";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { clearQuoteDrafts } from "@/features/chats/quotes";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { isMacPlatform } from "@/lib/platform";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const resizeListeners = new Map<Element, ResizeObserverCallback[]>();
window.ResizeObserver = class {
  constructor(private callback: ResizeObserverCallback) {}
  observe(target: Element) {
    const callbacks = resizeListeners.get(target) ?? [];
    callbacks.push(this.callback);
    resizeListeners.set(target, callbacks);
  }
  unobserve() {}
  disconnect() {}
};

function resize(target: Element, width: number) {
  Object.defineProperty(target, "clientWidth", {
    configurable: true,
    value: width,
  });
  Object.defineProperty(target, "getBoundingClientRect", {
    configurable: true,
    value: () =>
      ({
        width,
        height: 800,
        top: 0,
        left: 0,
        right: width,
        bottom: 800,
        x: 0,
        y: 0,
        toJSON() {
          return this;
        },
      }) as DOMRect,
  });
  act(() => {
    for (const callback of resizeListeners.get(target) ?? []) {
      callback(
        [{ target, contentRect: { width } } as ResizeObserverEntry],
        {} as ResizeObserver,
      );
    }
  });
}

beforeEach(() => {
  localStorage.clear();
  resizeListeners.clear();
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "resolve_attachment_uri") {
      const uri = (args as { uri?: string }).uri ?? "";
      return {
        id: uri.split("/").pop() ?? "att-1",
        display_name: "notes.md",
        original_filename: "notes.md",
        size_bytes: 512,
        kind: "local_snapshot",
        locator: "att-1/notes.md",
      };
    }
    if (command === "attachment_preview") {
      return {
        attachment: {
          id: "att-1",
          display_name: "notes.md",
          original_filename: "notes.md",
          size_bytes: 512,
          kind: "local_snapshot",
          locator: "att-1/notes.md",
        },
        status: "ready",
        kind: "text",
        text: "Attachment markdown content",
      };
    }
    return bridgeDefault(command, args as { id?: string; reference?: string });
  });
});

afterEach(() => {
  cleanup();
  clearQuoteDrafts();
  localStorage.clear();
  resizeListeners.clear();
  vi.restoreAllMocks();
});

function renderChats(
  chats: NonNullable<Parameters<typeof createMockChatClient>[0]>["chats"],
  options?: {
    sharedClient?: ReturnType<typeof createMockChatClient>;
    tabs?: ReturnType<typeof createOwnerTabsRegistry>;
  },
) {
  const client =
    options?.sharedClient ??
    createMockChatClient(chats ? { chats } : undefined);
  vi.spyOn(client, "fileDiff").mockImplementation(async (_chatId, path) => ({
    path,
    binary: false,
    revision: `diff ${path}`,
    hunks: [
      {
        old_start: 1,
        old_count: 1,
        new_start: 1,
        new_count: 2,
        lines: [
          { kind: "context", text: "export const ok = true;" },
          { kind: "add", text: `// changed ${path}` },
        ],
      },
    ],
  }));
  vi.spyOn(client, "turnChanges").mockResolvedValue({
    files: ["src/app.ts", "src/router.ts"].map((path) => ({
      path,
      paths: [path, `/repo/${path}`],
      from: null,
      incomplete: false,
      diffs: [],
    })),
    commands: [],
    incomplete: false,
  });
  vi.spyOn(client, "attachmentPreview").mockResolvedValue({
    kind: "text",
    text: "Read-only attachment contents",
  });
  vi.spyOn(client, "readLocalImage").mockResolvedValue(
    "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
  );
  vi.spyOn(client, "backgroundTaskOutput").mockResolvedValue({
    text: "worker log line 1\n",
    offset: 0,
    next_offset: 18,
    size: 18,
    truncated: false,
    complete: true,
  });
  const result = render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          {options?.tabs ? (
            <MainObjectTabsProvider registry={options.tabs}>
              <ChatsView />
            </MainObjectTabsProvider>
          ) : (
            <ChatsView />
          )}
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  return { client, ...result };
}

test("opens a Step screenshot in the Chat tabs and returns keyboard focus to its Step", async () => {
  const user = userEvent.setup();
  const pictureId = "00000000-0000-4000-8000-000000000007";
  const { client } = renderChats([
    {
      chat: chatState({
        id: "c-pictures",
        title: "Screenshot review",
        activity: "working",
      }),
      items: [
        {
          kind: "user",
          id: "ask",
          at: "2027-01-01T10:00:00Z",
          text: "Check the page",
          delivery: "delivered",
        },
        {
          kind: "steps",
          id: "capture",
          at: "2027-01-01T10:00:05Z",
          steps: [
            {
              kind: "other",
              target: "Check the print panel",
              state: "done",
              pictures: [
                { kind: "screenshot", id: pictureId, width: 1280, height: 720 },
              ],
            },
          ],
        },
      ],
    },
  ]);
  vi.spyOn(client, "readStepPicture").mockResolvedValue(
    Uint8Array.of(137, 80, 78, 71, 13, 10, 26, 10),
  );
  await user.click(
    await screen.findByRole("button", { name: /^Screenshot review/ }),
  );
  await user.click(
    await screen.findByRole("button", { name: "Open screenshot 1" }),
  );
  const gallery = await screen.findByRole("region", { name: "Screenshots" });
  expect(within(gallery).getByText("1 of 1")).toBeTruthy();
  for (const key of Object.keys(localStorage)) {
    expect(localStorage.getItem(key)).not.toContain(pictureId);
  }
  await user.click(
    within(gallery).getByRole("button", { name: "Show in Chat" }),
  );
  await waitFor(() =>
    expect(document.activeElement?.getAttribute("data-chat-search")).toBe(
      "capture:0",
    ),
  );
});

test("New Design keeps the pending question reachable as the canvas takes turns with Chat", async () => {
  const chatId = "gift-card-chat";
  const defaults = bridge.invoke.getMockImplementation();
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "design_new")
      return {
        asked: true,
        title: null,
        attempt_id: null,
        artifact_id: null,
        screens: 0,
        stopped: false,
      };
    return defaults?.(command, args);
  });
  const user = userEvent.setup();
  const tabs = createOwnerTabsRegistry();
  tabs.forOwner({ kind: "chat", id: chatId }).open(newDesignTarget(chatId), {
    keep: true,
  });
  const { client } = renderChats(
    [
      {
        chat: chatState({
          id: chatId,
          title: "Gift cards",
          activity: "waiting",
        }),
      },
    ],
    { tabs },
  );
  const answer = vi.spyOn(client, "answer");
  await user.click(await screen.findByRole("button", { name: /^Gift cards/ }));
  const design = await screen.findByRole("tab", {
    name: "New Design",
    selected: true,
  });
  await screen.findByText("You can close this tab before work starts.");
  const layout = design.closest(".chat-layout")!;

  resize(layout, 700);
  await user.click(screen.getByRole("button", { name: "Tabs" }));
  expect(design.closest("[hidden]")).toBeNull();
  act(() =>
    client.push(chatId, {
      id: "delivery-question",
      at: "2027-01-01T10:00:00Z",
      kind: "request",
      request: "question",
      title: "How should people receive the gift card?",
      options: [
        { id: "email", label: "Email it" },
        { id: "print", label: "Print at home" },
      ],
      free_text: true,
      state: "pending",
    }),
  );
  const email = await screen.findByRole("button", { name: "Email it" });
  const print = screen.getByRole("button", { name: "Print at home" });
  expect(email.closest("[inert]")).toBeNull();
  expect(design.closest("[hidden]")).toBeTruthy();
  await user.click(screen.getByRole("button", { name: "Tabs" }));
  expect(design.closest("[hidden]")).toBeNull();
  expect(email.closest("[inert]")).toBeTruthy();

  resize(layout, 1344);
  email.focus();
  // A 900px window leaves 804px after the Workspace and Chats rails.
  resize(layout, 804);
  expect(design.closest("[hidden]")).toBeNull();
  expect(email.closest("[inert]")).toBeNull();
  expect(document.activeElement).toBe(email);
  await user.tab();
  expect(document.activeElement).toBe(print);

  resize(layout, 700);
  expect(design.closest("[hidden]")).toBeTruthy();
  expect(email.closest("[inert]")).toBeNull();
  expect(document.activeElement).toBe(print);
  await user.click(screen.getByRole("button", { name: "Tabs" }));
  expect(design.closest("[hidden]")).toBeNull();
  expect(email.closest("[inert]")).toBeTruthy();
  resize(layout, 804);
  expect(email.closest("[inert]")).toBeNull();
  expect(design.closest("[hidden]")).toBeNull();
  expect(design.getAttribute("aria-selected")).toBe("true");

  resize(layout, 1344);
  email.focus();
  await user.keyboard("{Enter}");
  expect(answer).toHaveBeenCalledWith(chatId, "delivery-question", {
    option_id: "email",
  });
});

describe("Chat header v4, Details > Context branch telemetry, and ⋯ menu", () => {
  test("header omits Working status, drops branch chip into Details > Context, and ends with ⋯, Details, Tabs", async () => {
    const user = userEvent.setup();
    renderChats([
      {
        chat: chatState({
          id: "c1",
          title: "Rate limiter",
          activity: "working",
          folder: {
            path: "/repo/wt-rate",
            name: "wt-rate",
            missing: false,
            branch: {
              kind: "branch",
              name: "feat/rate-limit",
            },
          },
        }),
        items: [
          {
            id: "u1",
            at: "2026-12-01T10:00:00Z",
            kind: "user",
            text: "Implement sliding window",
            delivery: "delivered",
          },
        ],
      },
    ]);

    await user.click(
      await screen.findByRole("button", { name: /^Rate limiter/ }),
    );
    const header = document.querySelector("[data-chat-header]") as HTMLElement;
    expect(header).toBeTruthy();

    expect(within(header).queryByText("Working")).toBeNull();
    expect(header.querySelector("[data-header-context]")).toBeNull();
    expect(within(header).queryByText("feat/rate-limit")).toBeNull();

    const actions = header.querySelector(".detail-actions") as HTMLElement;
    const buttons = Array.from(actions.querySelectorAll("button"));
    // Design v4: icon-only toggles that keep their accessible names.
    expect(buttons.map((button) => button.getAttribute("aria-label"))).toEqual([
      "Chat actions",
      "Details",
      "Tabs",
    ]);
    expect(buttons.every((button) => !button.textContent?.trim())).toBe(true);

    const tabsBtn = within(header).getByRole("button", { name: /^Tabs/ });
    expect(tabsBtn.getAttribute("aria-pressed")).toBe("false");
    expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();

    const detailsBtn = within(header).getByRole("button", { name: /^Details/ });
    await user.click(detailsBtn);
    const details = await screen.findByRole("complementary", {
      name: "Chat details",
    });
    expect(within(details).getByText("Context")).toBeTruthy();
    expect(within(details).getByText(/feat\/rate-limit/)).toBeTruthy();
    expect(within(details).getByText(/wt-rate/)).toBeTruthy();
  });

  test("attention indicator places 6px amber dot on Details button", async () => {
    const user = userEvent.setup();
    renderChats([
      {
        chat: chatState({
          id: "c-attn",
          title: "Needs Review",
          activity: "waiting",
        }),
        items: [
          {
            id: "req-1",
            at: "2026-12-01T10:00:00Z",
            kind: "request",
            request: "approval",
            title: "Run cargo test",
            options: [{ id: "allow", label: "Allow" }],
            free_text: false,
            state: "pending",
          },
        ],
      },
    ]);

    await user.click(
      await screen.findByRole("button", { name: /^Needs Review/ }),
    );
    await screen.findByRole("heading", { name: "Needs Review" });
    const header = document.querySelector("[data-chat-header]") as HTMLElement;
    const detailsBtn = await within(header).findByRole("button", {
      name: /^Details/i,
    });
    const dot = detailsBtn.querySelector(
      '[data-slot="status-dot"][data-tone="attention"]',
    );
    expect(dot, detailsBtn.outerHTML).toBeTruthy();
    expect(dot?.parentElement).toBe(detailsBtn);
  });

  test("Details starts closed in column mode even with sub-agents, remembers per Chat, and keeps amber dot off for failed sub-agents", async () => {
    const user = userEvent.setup();
    renderChats([
      {
        chat: chatState({
          id: "c-sa-closed",
          title: "Sub-agent Chat A",
          sub_agents: [
            {
              id: "sa-failed",
              title: "Check retries",
              status: "failed",
              detail: "Timed out",
              started_at: "2026-12-01T10:00:00Z",
              ended_at: "2026-12-01T10:01:00Z",
              runs: 1,
              steps_count: 2,
              files_changed: 0,
              capabilities: {
                brief: true,
                text: true,
                reasoning: true,
                model: true,
                end: true,
                stop: false,
                resume: false,
                direct_message: false,
              },
            },
          ],
        }),
        items: [],
      },
      {
        chat: chatState({
          id: "c-sa-other",
          title: "Sub-agent Chat B",
          sub_agents: [
            {
              id: "sa-b",
              title: "Scan routes",
              status: "completed",
              started_at: "2026-12-01T10:02:00Z",
              ended_at: "2026-12-01T10:03:00Z",
              runs: 1,
              steps_count: 1,
              files_changed: 0,
              capabilities: {
                brief: true,
                text: true,
                reasoning: true,
                model: true,
                end: true,
                stop: false,
                resume: false,
                direct_message: false,
              },
            },
          ],
        }),
        items: [],
      },
    ]);

    const workspace = document.querySelector(".plan-workspace") as HTMLElement;
    resize(workspace, 1600);
    await user.click(
      await screen.findByRole("button", { name: /^Sub-agent Chat A/ }),
    );
    await screen.findByRole("heading", { name: "Sub-agent Chat A" });
    const layout = document.querySelector(".chat-layout") as HTMLElement;
    resize(layout, 1400);

    // Closed by default even in wide column mode with a sub-agent.
    const toggleA = screen.getByRole("button", { name: /^Details/ });
    expect(toggleA.getAttribute("aria-pressed")).toBe("false");
    expect(
      screen.queryByRole("complementary", { name: "Chat details" }),
    ).toBeNull();
    // Failed sub-agent never triggers the amber dot.
    expect(
      toggleA.querySelector('[data-slot="status-dot"][data-tone="attention"]'),
    ).toBeNull();

    // Opening Chat A's Details persists for Chat A while Chat B stays closed.
    await user.click(toggleA);
    expect(
      await screen.findByRole("complementary", { name: "Chat details" }),
    ).toBeTruthy();
    await user.click(screen.getByRole("button", { name: /^Sub-agent Chat B/ }));
    await screen.findByRole("heading", { name: "Sub-agent Chat B" });
    resize(document.querySelector(".chat-layout") as HTMLElement, 1400);
    expect(
      screen
        .getByRole("button", { name: /^Details/ })
        .getAttribute("aria-pressed"),
    ).toBe("false");
    expect(
      screen.queryByRole("complementary", { name: "Chat details" }),
    ).toBeNull();

    await user.click(screen.getByRole("button", { name: /^Sub-agent Chat A/ }));
    await screen.findByRole("heading", { name: "Sub-agent Chat A" });
    resize(document.querySelector(".chat-layout") as HTMLElement, 1400);
    expect(
      await screen.findByRole("complementary", { name: "Chat details" }),
    ).toBeTruthy();
  });

  test("Find, Expand, and Close move into ⋯ while preserving Mod+F Find shortcut", async () => {
    const user = userEvent.setup();
    renderChats([
      {
        chat: chatState({ id: "c-menu", title: "Shortcut Chat" }),
        items: [
          {
            id: "u1",
            at: "2026-12-01T10:00:00Z",
            kind: "user",
            text: "hello keyword",
            delivery: "delivered",
          },
        ],
      },
    ]);

    await user.click(
      await screen.findByRole("button", { name: /^Shortcut Chat/ }),
    );
    const header = document.querySelector("[data-chat-header]") as HTMLElement;

    expect(
      within(header).queryByRole("button", { name: "Find in Chat" }),
    ).toBeNull();
    expect(
      within(header).queryByRole("button", { name: "Expand Chat" }),
    ).toBeNull();
    expect(
      within(header).queryByRole("button", { name: "Close Chat" }),
    ).toBeNull();

    fireEvent.keyDown(header, { key: "f", ctrlKey: true });
    expect(
      await screen.findByRole("searchbox", { name: "Find in Chat" }),
    ).toBeTruthy();
    fireEvent.keyDown(document.activeElement ?? header, { key: "Escape" });

    fireEvent.keyDown(
      within(header).getByRole("button", { name: "Chat actions" }),
      { key: "Enter" },
    );
    const menu = await screen.findByRole("menu", { name: "Chat actions" });
    expect(
      within(menu).getByRole("menuitem", { name: /Find in Chat/ }),
    ).toBeTruthy();
    fireEvent.click(
      within(menu).getByRole("menuitem", { name: "Expand Chat" }),
    );
    expect(
      document.querySelector(".chats-workspace")?.getAttribute("data-single"),
    ).toBe("detail");

    fireEvent.keyDown(
      within(header).getByRole("button", { name: "Chat actions" }),
      { key: "Enter" },
    );
    const expandedMenu = await screen.findByRole("menu", {
      name: "Chat actions",
    });
    expect(
      within(expandedMenu).getByRole("menuitem", {
        name: "Show beside the list",
      }),
    ).toBeTruthy();
    fireEvent.click(
      within(expandedMenu).getByRole("menuitem", { name: "Close Chat" }),
    );
    expect(screen.queryByRole("heading", { name: "Shortcut Chat" })).toBeNull();
  });
});

describe("Details 480px rule, rail fold, Tabs panel & file preview workflows", () => {
  test.each([
    ["File", "ticketd://attachment/workspace/att-1"],
    ["Document", "ticketd://document/doc-notes"],
  ])(
    "returns from a single-pane %s to its Chat with the draft selection and transcript position",
    async (kind, target) => {
      const user = userEvent.setup();
      renderChats([
        {
          chat: chatState({
            id: "c-files",
            title: "Payment retries",
            links:
              kind === "Document"
                ? [{ kind: "document", id: "doc-notes", title: "Notes" }]
                : [],
          }),
          items: [
            {
              id: "receipt",
              at: "2026-12-01T10:00:00Z",
              kind: "response",
              text: `[Notes](${target})`,
              state: "complete",
            },
          ],
        },
      ]);
      await user.click(
        await screen.findByRole("button", { name: /^Payment retries/ }),
      );
      const layout = document.querySelector(".chat-layout")!;
      resize(layout, 1200);
      const draft = screen.getByRole<HTMLTextAreaElement>("textbox", {
        name: "Message Codex",
      });
      fireEvent.change(draft, { target: { value: "Check the receipt again" } });
      expect(draft.value).toBe("Check the receipt again");
      draft.setSelectionRange(10, 17);

      const opener = await screen.findByRole("button", {
        name: /^(Open )?Notes$/,
      });
      const transcript = opener.closest<HTMLElement>(".chat-scroll")!;
      transcript.scrollTop = 73;
      opener.focus();
      await user.keyboard("{Enter}");
      await screen.findByRole("tab", { name: "Notes", selected: true });
      expect(
        screen.getByRole("heading", { name: "Payment retries" }),
      ).toBeTruthy();

      resize(layout, 480);
      const back = screen.getByRole("button", {
        name: "Back to Payment retries",
      });
      expect(
        screen.queryByRole("separator", { name: "Resize Tabs" }),
      ).toBeNull();
      back.focus();
      await user.keyboard("{Enter}");

      await waitFor(() => expect(document.activeElement).toBe(opener));
      expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
      expect(transcript.scrollTop).toBe(73);
      const restoredDraft = screen.getByRole<HTMLTextAreaElement>("textbox", {
        name: "Message Codex",
      });
      expect(restoredDraft).toBe(draft);
      expect(restoredDraft.value).toBe("Check the receipt again");
      expect([
        restoredDraft.selectionStart,
        restoredDraft.selectionEnd,
      ]).toEqual([10, 17]);
      await user.click(screen.getByRole("button", { name: "Tabs" }));
      expect(
        screen.getByRole("tab", { name: "Notes", selected: true }),
      ).toBeTruthy();
      await user.click(screen.getByRole("button", { name: "Close Notes" }));
      await waitFor(() => expect(document.activeElement).toBe(opener));
      expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();

      await user.keyboard("{Enter}");
      const tab = await screen.findByRole("tab", {
        name: "Notes",
        selected: true,
      });
      transcript.scrollTop = 200;
      tab.focus();
      await user.keyboard(
        isMacPlatform() ? "{Meta>}w{/Meta}" : "{Control>}w{/Control}",
      );
      expect(screen.queryByRole("tab", { name: "Notes" })).toBeNull();
      expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
      await waitFor(() => expect(document.activeElement).toBe(opener));
      expect(transcript.scrollTop).toBe(73);
      expect(draft.value).toBe("Check the receipt again");
      expect([draft.selectionStart, draft.selectionEnd]).toEqual([10, 17]);
    },
  );

  const richItems: TranscriptItem[] = [
    {
      id: "u1",
      at: "2026-12-01T10:00:00Z",
      kind: "user",
      text: "Check attached image and [Notes](ticketd://attachment/workspace/att-1)",
      delivery: "delivered",
      attachments: [
        { id: "sent-1", name: "spec.txt", media_type: "text/plain" },
      ],
    },
    {
      id: "r1",
      at: "2026-12-01T10:01:00Z",
      kind: "files",
      turn_id: "turn-1",
      state: "ended",
      files: [
        {
          path: "src/app.ts",
          open_path: "/repo/src/app.ts",
          kind: "modified",
          confirmed: true,
        },
        {
          path: "src/router.ts",
          open_path: "/repo/src/router.ts",
          kind: "modified",
          confirmed: true,
        },
      ],
    },
    {
      id: "cmd-1",
      at: "2026-12-01T10:02:00Z",
      kind: "steps",
      steps: [
        {
          kind: "run",
          target: "npm test",
          command: "npm test",
          description: "Run unit tests",
          exit_code: 0,
          state: "done",
          output: Array.from(
            { length: 14 },
            (_, i) => `PASS line ${i + 1}`,
          ).join("\n"),
        },
      ],
    },
    {
      id: "a1",
      at: "2026-12-01T10:03:00Z",
      kind: "response",
      state: "complete",
      text: "Updated files and captured proof:\n\n[Notes](ticketd://attachment/workspace/att-1)\n\n![Proof](proof.png)",
    },
  ];

  test("Details renders inline at >=480px remaining, docks below 480px live on resize, dismisses on Escape/outside click, and folds Chats rail", async () => {
    const user = userEvent.setup();
    renderChats([
      {
        chat: chatState({ id: "c-480", title: "Boundary Chat" }),
        items: richItems,
      },
    ]);

    const workspace = document.querySelector(".plan-workspace") as HTMLElement;
    resize(workspace, 1400);

    await user.click(
      await screen.findByRole("button", { name: /^Boundary Chat/ }),
    );
    await screen.findByRole("heading", { name: "Boundary Chat" });

    const layout = document.querySelector(".chat-layout") as HTMLElement;
    // Wide enough when Tabs panel closed: 740px - 260 = 480px -> inline column
    resize(layout, 740);
    await user.click(screen.getByRole("button", { name: /^Details/ }));
    expect(
      await screen.findByRole("complementary", { name: "Chat details" }),
    ).toBeTruthy();
    expect(screen.queryByRole("dialog", { name: "Details" })).toBeNull();

    // Below 480px remaining when closed (739 - 260 = 479) -> docked popover
    // Details steps aside quietly instead of ambushing with a popover.
    resize(layout, 739);
    await waitFor(() =>
      expect(
        screen.queryByRole("complementary", { name: "Chat details" }),
      ).toBeNull(),
    );
    expect(screen.queryByRole("dialog", { name: "Details" })).toBeNull();
    await user.click(screen.getByRole("button", { name: /^Details/ }));
    expect(await screen.findByRole("dialog", { name: "Details" })).toBeTruthy();

    // Escape dismisses docked Details popover
    fireEvent.keyDown(document.activeElement ?? layout, { key: "Escape" });
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "Details" })).toBeNull(),
    );

    // Outside click dismisses docked Details popover
    await user.click(screen.getByRole("button", { name: /^Details/ }));
    expect(await screen.findByRole("dialog", { name: "Details" })).toBeTruthy();
    fireEvent.pointerDown(
      screen.getByRole("heading", { name: "Boundary Chat" }),
    );
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "Details" })).toBeNull(),
    );

    // Open Tabs panel -> folds Chats list to 48px rail even on wide 1500px workspace
    resize(layout, 1260);
    await user.click(screen.getByRole("button", { name: /^Tabs/ }));
    expect(
      await screen.findByRole("complementary", { name: "Tabs" }),
    ).toBeTruthy();
    expect(
      await screen.findByRole("button", { name: "Expand Chat list" }),
    ).toBeTruthy();
    expect(screen.getByText("No tabs yet")).toBeTruthy();

    // At 1260 with 520px Tabs open + 260px Details: remaining = 480px -> inline column
    await user.click(screen.getByRole("button", { name: /^Details/ }));
    expect(
      await screen.findByRole("complementary", { name: "Chat details" }),
    ).toBeTruthy();
    expect(screen.queryByRole("dialog", { name: "Details" })).toBeNull();

    // Widening panel by 10px via keyboard crosses below 480px -> auto-docks Details popover live
    const separator = screen.getByRole("separator", {
      name: "Resize Tabs",
    });
    fireEvent.keyDown(separator, { key: "ArrowLeft" });
    await waitFor(() =>
      expect(
        screen.queryByRole("complementary", { name: "Chat details" }),
      ).toBeNull(),
    );
    expect(screen.queryByRole("dialog", { name: "Details" })).toBeNull();
    await user.click(screen.getByRole("button", { name: /^Details/ }));
    expect(await screen.findByRole("dialog", { name: "Details" })).toBeTruthy();

    // Selecting a file inside docked Details popover closes popover and opens preview tab
    const detailsDialog = screen.getByRole("dialog", { name: "Details" });
    await user.click(
      within(detailsDialog).getByRole("button", { name: /src\/app\.ts/ }),
    );
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "Details" })).toBeNull(),
    );
    const tabsPanel = screen.getByRole("complementary", { name: "Tabs" });
    const appTab = within(tabsPanel).getByRole("tab", {
      name: "Turn Changes",
      selected: true,
    });
    const appHeading = await within(tabsPanel).findByRole("heading", {
      name: /app\.ts/,
    });
    expect(document.activeElement).toBe(appHeading);
    expect(appTab.closest(".tabs-tab")?.classList.contains("preview")).toBe(
      true,
    );

    // Shrinking panel back to 520px restores inline column and highlights active file row
    fireEvent.keyDown(separator, { key: "ArrowRight" });
    await user.click(screen.getByRole("button", { name: /^Details/ }));
    const detailsCol = await screen.findByRole("complementary", {
      name: "Chat details",
    });
    expect(
      within(detailsCol)
        .getByRole("button", { name: /src\/app\.ts/ })
        .getAttribute("aria-current"),
    ).toBe("true");
  });

  test("Turn Changes jumps to the selected file, replaces its preview, and survives reload when kept", async () => {
    const user = userEvent.setup();
    const sharedClient = createMockChatClient({
      chats: [
        {
          chat: chatState({
            id: "c-files",
            title: "Files Chat",
            background_tasks: [
              {
                id: "bg-1",
                native_id: "native-bg-1",
                kind: "command",
                state: "running",
                title: "Dev server",
                command: "npm run dev",
                started_at: new Date().toISOString(),
                stoppable: true,
                output_available: true,
                output_source: "none",
              },
            ],
          }),
          items: richItems,
        },
        {
          chat: chatState({ id: "c-other", title: "Second Chat" }),
          items: [
            {
              id: "r2",
              at: "2026-12-01T11:00:00Z",
              kind: "files",
              turn_id: "turn-2",
              state: "ended",
              files: [
                {
                  path: "src/second.ts",
                  open_path: "/repo/src/second.ts",
                  kind: "modified",
                  confirmed: true,
                },
              ],
            },
          ],
        },
      ],
    });
    const { unmount } = renderChats([], { sharedClient });

    const workspace = document.querySelector(".plan-workspace") as HTMLElement;
    resize(workspace, 1500);

    await user.click(
      await screen.findByRole("button", { name: /^Files Chat/ }),
    );
    await screen.findByRole("heading", { name: "Files Chat" });
    const layout = document.querySelector(".chat-layout") as HTMLElement;
    resize(layout, 1400);

    // Open Details inline and open src/app.ts -> opens italic preview tab
    await user.click(screen.getByRole("button", { name: /^Details/ }));
    const details = await screen.findByRole("complementary", {
      name: "Chat details",
    });
    await user.click(
      within(details).getByRole("button", { name: /src\/app\.ts/ }),
    );
    const panel = await screen.findByRole("complementary", { name: "Tabs" });
    const turnTab = within(panel).getByRole("tab", {
      name: "Turn Changes",
      selected: true,
    });

    // A second file from this Turn focuses its own heading in the same tab.
    await user.click(
      within(details).getByRole("button", { name: /src\/router\.ts/ }),
    );
    const routerHeading = await within(panel).findByRole("heading", {
      name: /router\.ts/,
    });
    await waitFor(() => expect(document.activeElement).toBe(routerHeading));
    expect(
      within(panel).getByRole("tab", { name: "Turn Changes", selected: true }),
    ).toBe(turnTab);
    const sentSpec = () =>
      within(screen.getByRole("region", { name: "Files Chat" })).getByRole(
        "button",
        { name: /spec\.txt/ },
      );

    await user.click(sentSpec());
    expect(
      within(panel).queryByRole("tab", { name: "Turn Changes" }),
    ).toBeNull();
    expect(
      within(panel).getByRole("tab", { name: "spec.txt", selected: true }),
    ).toBeTruthy();
    await user.click(
      within(details).getByRole("button", { name: /src\/router\.ts/ }),
    );
    const routerTab = within(panel).getByRole("tab", {
      name: "Turn Changes",
      selected: true,
    });
    expect(routerTab.closest(".tabs-tab")?.classList.contains("preview")).toBe(
      true,
    );

    expect(
      within(panel).getByRole("tab", {
        description: /next item replaces this preview.*press Enter to keep it/,
      }),
    ).toBeTruthy();

    // Double-clicking keeps it; next file (sent spec.txt) opens beside it
    fireEvent.doubleClick(routerTab);
    expect(routerTab.closest(".tabs-tab")?.classList.contains("preview")).toBe(
      false,
    );
    await user.click(
      within(
        document.querySelector(
          "section.ticket-detail.chat-pane",
        ) as HTMLElement,
      ).getByRole("button", { name: /spec\.txt/ }),
    );
    expect(
      within(panel).getByRole("tab", { name: "Turn Changes" }),
    ).toBeTruthy();
    expect(
      within(panel).getByRole("tab", { name: "spec.txt", selected: true }),
    ).toBeTruthy();

    // Also open command output & background task into kept/preview slots
    fireEvent.doubleClick(within(panel).getByRole("tab", { name: "spec.txt" }));
    await user.click(
      within(details).getByRole("button", { name: /^Shell Dev server/ }),
    );
    expect(
      within(panel).getByRole("tab", { name: /Dev server/i, selected: true }),
    ).toBeTruthy();

    // Switch back to the kept Turn Changes tab and expand and restore it.
    await user.click(within(panel).getByRole("tab", { name: "Turn Changes" }));

    await user.click(
      within(panel).getByRole("button", { name: "Expand Tabs" }),
    );
    expect(panel.hasAttribute("data-expanded")).toBe(true);
    fireEvent.keyDown(panel, { key: "Escape" });
    expect(panel.hasAttribute("data-expanded")).toBe(false);

    // Switch to Second Chat -> separate closed state; switching back preserves c-files tabs
    await user.click(
      await screen.findByRole("button", { name: "Expand Chat list" }),
    );
    await user.click(
      await screen.findByRole("button", { name: /^Second Chat/ }),
    );
    await screen.findByRole("heading", { name: "Second Chat" });
    expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();

    await user.click(
      await screen.findByRole("button", { name: /^Files Chat/ }),
    );
    const restoredPanel = await screen.findByRole("complementary", {
      name: "Tabs",
    });
    expect(
      within(restoredPanel).getByRole("tab", { name: "Turn Changes" }),
    ).toBeTruthy();
    expect(
      within(restoredPanel).getByRole("tab", { name: "spec.txt" }),
    ).toBeTruthy();

    // Unmount and remount fresh app instance -> localStorage restores Files Chat's panel & tabs
    unmount();
    renderChats([], { sharedClient });
    await user.click(
      await screen.findByRole("button", { name: /^Files Chat/ }),
    );
    const reloadedPanel = await screen.findByRole("complementary", {
      name: "Tabs",
    });
    expect(
      within(reloadedPanel).getByRole("tab", { name: "Turn Changes" }),
    ).toBeTruthy();
    expect(
      within(reloadedPanel).getByRole("tab", { name: "spec.txt" }),
    ).toBeTruthy();
  });

  test("opens attachment, local image, and command output tabs, keeps diff review comments + ReviewBatchBar working, and supports reduced motion", async () => {
    const originalMatchMedia = window.matchMedia;
    window.matchMedia = ((query: string) => ({
      matches: query.includes("prefers-reduced-motion"),
      media: query,
      onchange: null,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    })) as unknown as typeof window.matchMedia;

    try {
      const user = userEvent.setup();
      const { client } = renderChats([
        {
          chat: chatState({ id: "c-files", title: "All Kinds Chat" }),
          items: [
            ...richItems,
            {
              id: "edit-request",
              at: "2026-12-01T10:04:00Z",
              kind: "user",
              text: "Make that change in app.ts",
              delivery: "delivered",
            },
            {
              id: "edit-step",
              at: "2026-12-01T10:05:00Z",
              kind: "steps",
              steps: [
                {
                  kind: "edit",
                  state: "done",
                  target: "/repo/src/app.ts",
                  targets: [{ text: "/repo/src/app.ts" }],
                },
              ],
            },
          ],
        },
      ]);
      const openExternalSpy = vi
        .spyOn(client, "openFile")
        .mockResolvedValue(undefined);

      const workspace = document.querySelector(
        ".plan-workspace",
      ) as HTMLElement;
      resize(workspace, 1500);
      await user.click(
        await screen.findByRole("button", { name: /^All Kinds Chat/ }),
      );
      await screen.findByRole("heading", { name: "All Kinds Chat" });
      const layout = document.querySelector(".chat-layout") as HTMLElement;
      resize(layout, 1400);

      // Attachment link in response -> opens preview tab, keep it
      const mainPane = screen.getByRole("region", { name: "All Kinds Chat" });
      await user.click(
        await within(mainPane).findByRole("button", {
          name: /^(Open\s+)?(Notes|notes\.md)$/i,
        }),
      );
      const panel = await screen.findByRole("complementary", { name: "Tabs" });
      const notesTab = within(panel).getByRole("tab", {
        name: "Notes",
        selected: true,
      });
      notesTab.focus();
      fireEvent.doubleClick(notesTab);
      expect(document.activeElement).toBe(notesTab);
      expect(notesTab.closest(".tabs-tab")?.classList.contains("preview")).toBe(
        false,
      );

      // Image thumbnail in assistant response -> opens image tab, keep it
      await user.click(
        within(mainPane).getByRole("button", { name: /Open Proof/i }),
      );
      const imageTab = within(panel).getByRole("tab", {
        name: "proof.png",
        selected: true,
      });
      fireEvent.doubleClick(imageTab);

      // The lone command opens straight to its output.
      const commandClip = vi
        .spyOn(HTMLElement.prototype, "scrollHeight", "get")
        .mockReturnValue(320);
      const commandViewport = vi
        .spyOn(HTMLElement.prototype, "clientHeight", "get")
        .mockReturnValue(200);
      try {
        await user.click(
          within(mainPane).getByRole("button", { name: "Run unit tests" }),
        );
        await user.click(
          within(mainPane).getByRole("button", { name: "Open in tab" }),
        );
        expect(
          within(panel).getByRole("tab", { selected: true }).textContent,
        ).toContain("npm test");
      } finally {
        commandViewport.mockRestore();
        commandClip.mockRestore();
      }

      // Open the Step's full diff and send a review comment to the Composer.
      await user.click(
        within(mainPane).getByRole("button", {
          name: /Preview Edited .*app\.ts/,
        }),
      );
      await user.click(
        await within(mainPane).findByRole("button", {
          name: "Open full diff →",
        }),
      );
      await within(panel).findByRole("tab", { name: "app.ts", selected: true });
      await user.click(
        await within(panel).findByRole("button", { name: "Open externally" }),
      );
      expect(openExternalSpy).toHaveBeenCalledWith(
        "c-files",
        "/repo/src/app.ts",
      );
      const commentBtn = await within(panel).findByRole("button", {
        name: "Add review comment on line 1",
      });
      await user.click(commentBtn);
      const commentBox = await within(panel).findByRole("textbox", {
        name: "Review comment for line 1",
      });
      await user.type(commentBox, "Check edge case");
      await user.click(
        within(panel).getByRole("button", { name: "Add to chat" }),
      );
      expect(await within(mainPane).findByText("Check edge case")).toBeTruthy();
    } finally {
      window.matchMedia = originalMatchMedia;
    }
  });
});
