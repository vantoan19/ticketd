// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import { ticketFor } from "@/features/tickets/open-ticket/parts/ticket-fixture";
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
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import {
  ChatError,
  type ChatFileDiff,
  ChatClientContext,
  type TranscriptItem,
} from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { ChatArtifactInspector } from "@/features/chats/ChatArtifactInspector";
import { type TabTarget } from "@/features/tabs/owner-tabs";
import { claudeTasks } from "@/features/chats/background-task-fixtures";
import {
  chatState,
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";
import { pickHandover } from "@/features/chats/handover/use-handover";
import {
  handoverSituation,
  SITUATION_PARTIES,
} from "@/features/chats/handover/situations";
import { clearQuoteDrafts } from "@/features/chats/quotes";
import { useChatFeature } from "@/features/chats/use-chats";
import { closeBackLayer } from "@/lib/back-layers";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";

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
  act(() => {
    for (const callback of resizeListeners.get(target) ?? []) {
      callback(
        [{ target, contentRect: { width } } as ResizeObserverEntry],
        {} as ResizeObserver,
      );
    }
  });
}

function Asker({ chatId }: { chatId: string }) {
  const { requestChat } = useChatFeature();
  return (
    <button
      type="button"
      onClick={() => requestChat({ kind: "open", chatId, retention: "active" })}
    >
      Ask to open
    </button>
  );
}

function inspectorDiff(path: string): ChatFileDiff {
  return {
    path,
    binary: false,
    revision: `recorded ${path}`,
    hunks: [
      {
        old_start: 1,
        old_count: 1,
        new_start: 1,
        new_count: 2,
        lines: [
          { kind: "context", text: "fn main() {" },
          { kind: "add", text: `  // updated ${path}` },
        ],
      },
    ],
  };
}

function setup(chat: MockChat, options?: { defaultBeside?: string | null }) {
  const client = createMockChatClient({ chats: [chat] });
  vi.spyOn(client, "fileDiff").mockImplementation(async (_chatId, path) =>
    inspectorDiff(path),
  );
  const recorded = chat.items?.find((item) => item.id === "files-1");
  if (recorded?.kind === "files") {
    vi.spyOn(client, "turnChanges").mockImplementation(async (_chatId, id) => ({
      files:
        id === recorded.id
          ? recorded.files.map(({ path }) => ({
              path,
              paths: [path],
              from: null,
              diffs: [inspectorDiff(path)],
              incomplete: false,
            }))
          : [],
      commands: [],
      incomplete: false,
    }));
  }
  vi.spyOn(client, "attachmentPreview").mockImplementation(async () => ({
    kind: "text",
    text: "Side-by-side attachment preview",
  }));
  vi.spyOn(client, "backgroundTaskOutput").mockResolvedValue({
    text: "line 1: ok\n",
    offset: 0,
    next_offset: 11,
    size: 11,
    truncated: false,
    complete: true,
  });

  function Harness() {
    const [beside, setBeside] = useState<string | null>(
      options?.defaultBeside ?? null,
    );
    return (
      <ChatClientContext value={client}>
        <ChatProvider>
          <Asker chatId={chat.chat.id} />
          <TestReads>
            <ChatsView
              beside={beside}
              besideChat={beside ? chat.chat.id : null}
              onBeside={(reference) => setBeside(reference)}
            />
          </TestReads>
        </ChatProvider>
      </ChatClientContext>
    );
  }

  render(<Harness />);
  return { client };
}

async function openChat(title: string, width = 1500) {
  const workspace = document.querySelector(".plan-workspace")!;
  resize(workspace, width);
  await screen.findByRole("button", { name: new RegExp(`^${title}`) });
  fireEvent.click(screen.getByRole("button", { name: "Ask to open" }));
  await screen.findByRole("heading", { name: title });
  const layout = document.querySelector(".chat-layout");
  if (layout) resize(layout, width - 260);
  if (width >= 1040) {
    const header = document.querySelector("[data-chat-header]") as HTMLElement;
    const toggle = await within(header).findByRole("button", {
      name: /^Details/,
    });
    if (toggle.getAttribute("aria-pressed") === "false") {
      fireEvent.click(toggle);
    }
  }
  return { workspace, layout };
}

async function openStepDiff(
  user: ReturnType<typeof userEvent.setup>,
  file: string,
) {
  const transcript = within(
    screen.getByRole("region", { name: "Inspector conversation" }),
  );
  const work = transcript.queryByRole("button", {
    name: "Edited 2 files and read 1 file",
    expanded: false,
  });
  if (work) await user.click(work);
  const preview = transcript.getByRole("button", {
    name: `Preview Edited src/${file}`,
    expanded: false,
  });
  await user.click(preview);
  const details = document.getElementById(
    preview.getAttribute("aria-controls")!,
  )!;
  await user.click(
    await within(details).findByRole("button", { name: "Open full diff →" }),
  );
}

beforeEach(() => {
  localStorage.clear();
  const demoTicket = ticketFor("T-KQ29", { title: "Rate limit API" });
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "show_ticket") return demoTicket;
    return bridgeDefault(command, args as { id?: string; reference?: string });
  });
});

afterEach(() => {
  clearQuoteDrafts();
  cleanup();
  resizeListeners.clear();
  bridge.invoke.mockReset();
});

function inspectorChat(): MockChat {
  const base = claudeTasks();
  const at = "2026-12-08T12:00:00Z";
  return {
    chat: {
      ...base.chat.chat,
      id: "chat-insp",
      title: "Inspector conversation",
      activity: "idle",
      has_composer: true,
      links: [
        {
          kind: "ticket",
          id: "t-kq29",
          reference: "T-KQ29",
          title: "Rate limit API",
          status: "In progress",
        },
      ],
    },
    items: [
      ...(base.chat.items ?? []),
      {
        id: "user-1",
        kind: "user",
        turn_id: "t1",
        at,
        text: "Inspect files and ticket",
        delivery: "delivered",
        attachments: [
          { id: "notes", name: "notes.txt", media_type: "text/plain" },
          { id: "appendix", name: "appendix.txt", media_type: "text/plain" },
        ],
      },
      {
        id: "edit-steps",
        kind: "steps",
        turn_id: "t1",
        at,
        steps: (
          [
            { kind: "edit", path: "src/storage.rs" },
            { kind: "read", path: "src/workspace.rs" },
            { kind: "edit", path: "src/workspace.rs" },
          ] as const
        ).map(({ kind, path }) => ({
          kind,
          state: "done",
          target: path,
          targets: [{ text: path }],
        })),
      },
      {
        id: "files-1",
        kind: "files",
        turn_id: "t1",
        state: "ended",
        at,
        files: [
          {
            path: "src/storage.rs",
            open_path: "src/storage.rs",
            kind: "modified",
            confirmed: true,
            added_lines: 12,
            removed_lines: 4,
          },
          {
            path: "src/workspace.rs",
            open_path: "src/workspace.rs",
            kind: "modified",
            confirmed: true,
            added_lines: 5,
            removed_lines: 2,
          },
        ],
      },
    ],
  };
}

test.each([false, true])(
  "Quick Look returns to the same file reader before Escape closes direct inspector (compact: %s)",
  async (compact) => {
    const user = userEvent.setup();
    const chat = inspectorChat();
    const client = createMockChatClient({ chats: [chat] });
    vi.spyOn(client, "attachmentPreview").mockResolvedValue({
      kind: "text",
      text: "Side-by-side attachment preview",
    });
    const store = createOwnerTabsRegistry().forOwner({
      kind: "chat",
      id: chat.chat.id,
    });
    const notes: TabTarget = {
      kind: "sent",
      title: "notes.txt",
      file: { id: "notes", name: "notes.txt", media_type: "text/plain" },
    };
    const appendix: TabTarget = {
      kind: "sent",
      title: "appendix.txt",
      file: { id: "appendix", name: "appendix.txt", media_type: "text/plain" },
    };
    store.open(notes, { messageFiles: [notes, appendix] });
    const snapshot = await client.openChat(chat.chat.id);
    const onClose = vi.fn();
    function DirectInspector() {
      const [host, setHost] = useState<HTMLDivElement | null>(null);
      return (
        <ChatClientContext value={client}>
          <div ref={setHost}>
            <ChatArtifactInspector
              snapshot={snapshot}
              store={store}
              compact={compact}
              maximized={false}
              {...(compact && { drawerHost: host })}
              onBackToDetails={() => {}}
              onToggleMaximize={() => {}}
              onClose={onClose}
            />
          </div>
        </ChatClientContext>
      );
    }
    render(<DirectInspector />);

    const reader = await screen.findByRole("region", { name: "notes.txt" });
    expect(screen.getByRole("group", { name: "Preview files" })).toBeTruthy();
    reader.scrollTop = 126;
    const expand = screen.getByRole("button", { name: "Expand to Quick Look" });
    await user.click(expand);
    const quickLook = screen.getByRole("dialog", {
      name: "Quick Look: notes.txt",
    });
    expect(screen.queryByRole("group", { name: "Preview files" })).toBeNull();
    expect(within(quickLook).getByRole("region", { name: "notes.txt" })).toBe(
      reader,
    );
    const closeQuickLook = within(quickLook).getByRole("button", {
      name: "Close Quick Look",
    });
    expect(document.activeElement).toBe(closeQuickLook);
    await user.click(
      await within(quickLook).findByRole("button", { name: "Find" }),
    );
    const find = within(quickLook).getByRole("textbox", {
      name: "Find in the text",
    });
    closeQuickLook.focus();
    if (!compact) await user.keyboard("{Escape}");
    else fireEvent(quickLook, new Event("cancel", { cancelable: true }));
    expect(find.isConnected).toBe(false);
    expect(screen.getByRole("dialog", { name: "Quick Look: notes.txt" })).toBe(
      quickLook,
    );
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: /Quick Look/ })).toBeNull();
    expect(screen.getByRole("region", { name: "notes.txt" })).toBe(reader);
    expect(screen.getByRole("group", { name: "Preview files" })).toBeTruthy();
    expect(reader.scrollTop).toBe(126);
    expect(document.activeElement).toBe(expand);
    if (compact) {
      await user.keyboard("{Escape}");
      expect(onClose).toHaveBeenCalled();
    }
  },
);

test.each([
  [false, true],
  [true, false],
])(
  "Quick Look returns the same scriptless frame when compact changes from %s to %s",
  async (fromCompact, toCompact) => {
    const user = userEvent.setup();
    const chat = inspectorChat();
    const client = createMockChatClient({ chats: [chat] });
    vi.spyOn(client, "attachmentPreview").mockResolvedValue({
      kind: "html",
      text: "<h1>Release report</h1><p>Checks passed.</p>",
    });
    const store = createOwnerTabsRegistry().forOwner({
      kind: "chat",
      id: chat.chat.id,
    });
    store.open({
      kind: "sent",
      title: "notes.txt",
      file: { id: "notes", name: "notes.txt", media_type: "text/plain" },
    });
    const snapshot = await client.openChat(chat.chat.id);
    function DirectInspector({ compact }: { compact: boolean }) {
      const [host, setHost] = useState<HTMLDivElement | null>(null);
      return (
        <ChatClientContext value={client}>
          <div ref={setHost}>
            <ChatArtifactInspector
              snapshot={snapshot}
              store={store}
              compact={compact}
              maximized={false}
              {...(compact && { drawerHost: host })}
              onBackToDetails={() => {}}
              onToggleMaximize={() => {}}
              onClose={() => {}}
            />
          </div>
        </ChatClientContext>
      );
    }
    const { rerender } = render(<DirectInspector compact={fromCompact} />);
    const paneFrame =
      await screen.findByLabelText<HTMLIFrameElement>("Report: notes.txt");
    const paneWindow = paneFrame.contentWindow;
    Object.defineProperties(paneFrame, {
      offsetWidth: { value: 440 },
      offsetHeight: { value: 620 },
    });
    const expand = screen.getByRole("button", { name: "Expand to Quick Look" });
    await user.click(expand);
    const dialog = screen.getByRole("dialog", {
      name: "Quick Look: notes.txt",
    });
    const popupFrame = within(dialog)
      .getAllByLabelText<HTMLIFrameElement>("Report: notes.txt")
      .find((frame) => frame !== paneFrame)!;
    expect(paneFrame.getAttribute("aria-hidden")).toBe("true");
    expect(paneFrame.style.width).toBe("440px");
    expect(paneFrame.style.height).toBe("620px");
    expect(paneFrame.getAttribute("sandbox")).toBe("");
    expect(popupFrame.getAttribute("sandbox")).toBe("");

    rerender(<DirectInspector compact={toCompact} />);
    expect(screen.getByRole("dialog", { name: "Quick Look: notes.txt" })).toBe(
      dialog,
    );
    expect(popupFrame.isConnected).toBe(true);
    expect(
      screen.queryByRole("dialog", { name: "Artifact inspector" }),
    ).toBeNull();
    await user.keyboard("{Escape}");

    const inspector = screen.getByRole(toCompact ? "dialog" : "region", {
      name: toCompact ? "Artifact inspector" : "Artifact inspector reader",
    });
    expect(within(inspector).getByLabelText("Report: notes.txt")).toBe(
      paneFrame,
    );
    expect(screen.getByLabelText("Report: notes.txt")).toBe(paneFrame);
    expect(paneFrame.contentWindow).toBe(paneWindow);
    expect(paneFrame.getAttribute("aria-hidden")).toBeNull();
    expect(popupFrame.isConnected).toBe(false);
    expect(document.activeElement).toBe(expand);
  },
);

test("switching direct file references updates the preview tab and closing Tabs preserves transcript scroll", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation", 1600);
  const chat = within(
    screen.getByRole("region", { name: "Inspector conversation" }),
  );
  const first = chat.getByRole("button", { name: "notes.txt" });
  const second = chat.getByRole("button", { name: "appendix.txt" });
  const transcript = first.closest<HTMLElement>(".chat-scroll")!;
  transcript.scrollTop = 30;
  await user.click(first);
  const panel = await screen.findByRole("complementary", { name: "Tabs" });
  expect(
    within(panel).getByRole("tab", { name: "notes.txt", selected: true }),
  ).toBeTruthy();
  transcript.scrollTop = 530;
  await user.click(second);
  expect(
    within(panel).getByRole("tab", { name: "appendix.txt", selected: true }),
  ).toBeTruthy();
  await user.click(
    within(panel).getByRole("button", { name: "Close appendix.txt" }),
  );
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  await waitFor(() => expect(document.activeElement).toBe(second));
  expect(transcript.scrollTop).toBe(530);
  await user.keyboard("{Enter}");
  expect(
    screen.getByRole("tab", { name: "appendix.txt", selected: true }),
  ).toBeTruthy();
});

test("toggling Tabs on narrow widths closes the file panel cleanly", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation", 480);
  const opener = screen.getByRole("button", { name: "notes.txt" });
  await user.click(opener);
  const panel = await screen.findByRole("complementary", { name: "Tabs" });
  expect(
    within(panel).getByRole("tab", { name: "notes.txt", selected: true }),
  ).toBeTruthy();
  await user.click(screen.getByRole("button", { name: /^Tabs/ }));
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
});

test.each([0, 2])(
  "returning from a stopped task preserves newer Chat focus after %i animation frames",
  async (framesBeforeFocus) => {
    const chat = inspectorChat();
    chat.chat.background_tasks = chat.chat.background_tasks.filter(
      (task) => task.id === "bt-run",
    );
    setup(chat);
    await openChat("Inspector conversation", 480);
    const running = () =>
      within(screen.getByRole("group", { name: "Running in this Chat" }));
    fireEvent.click(
      running().getByRole("button", { name: /Run the API tests/ }),
    );
    const panel = within(
      await screen.findByRole("complementary", { name: "Tabs" }),
    );
    fireEvent.click(panel.getByRole("button", { name: "Stop task" }));
    await panel.findByText("Stopped");

    vi.useFakeTimers({
      toFake: ["requestAnimationFrame", "cancelAnimationFrame"],
    });
    try {
      fireEvent.click(
        panel.getByRole("button", { name: "Back to Inspector conversation" }),
      );
      expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
      expect(
        running().queryByRole("button", { name: /Run the API tests/ }),
      ).toBeNull();
      const agent = running().getByRole("button", {
        name: /Check limiter test coverage/,
      });
      act(() => {
        for (let i = 0; i < framesBeforeFocus; i++)
          vi.advanceTimersToNextFrame();
        agent.focus();
      });
      expect(document.activeElement).toBe(agent);
      act(() => {
        for (let i = framesBeforeFocus; i < 3; i++)
          vi.advanceTimersToNextFrame();
      });
      expect(document.activeElement).toBe(agent);
    } finally {
      vi.useRealTimers();
    }
  },
);

test("file stepping stays within the message and follows its order", async () => {
  const user = userEvent.setup();
  const chat = inspectorChat();
  const client = createMockChatClient({ chats: [chat] });
  vi.spyOn(client, "attachmentPreview").mockResolvedValue({
    kind: "text",
    text: "File contents",
  });
  const store = createOwnerTabsRegistry().forOwner({
    kind: "chat",
    id: chat.chat.id,
  });
  const report: TabTarget = {
    kind: "sent",
    title: "report.txt",
    file: { id: "report", name: "report.txt", media_type: "text/plain" },
  };
  const notes: TabTarget = {
    kind: "sent",
    title: "notes.txt",
    file: { id: "notes", name: "notes.txt", media_type: "text/plain" },
  };
  store.open(report, { messageFiles: [report, notes] });
  const snapshot = await client.openChat(chat.chat.id);
  render(
    <ChatClientContext value={client}>
      <ChatArtifactInspector
        snapshot={snapshot}
        store={store}
        compact={false}
        maximized={false}
        onBackToDetails={() => {}}
        onToggleMaximize={() => {}}
        onClose={() => {}}
      />
    </ChatClientContext>,
  );
  const navigation = screen.getByRole("group", {
    name: "Files in this message",
  });
  const previous = within(navigation).getByRole<HTMLButtonElement>("button", {
    name: "Previous file",
  });
  const next = within(navigation).getByRole<HTMLButtonElement>("button", {
    name: "Next file",
  });
  expect(previous.disabled).toBe(true);
  await screen.findByRole("region", { name: "report.txt" });
  await user.click(next);
  await screen.findByRole("region", { name: "notes.txt" });
  expect(next.disabled).toBe(true);
  await user.click(previous);
  expect(screen.getByRole("region", { name: "report.txt" })).toBeTruthy();
});

test("a merged reply steps through its own images in reading order", async () => {
  const at = "2026-12-08T12:00:00Z";
  const { client } = setup({
    chat: chatState({ id: "chat-insp", title: "Inspector conversation" }),
    items: [
      {
        id: "u1",
        at,
        kind: "user",
        text: "Show the results",
        delivery: "delivered",
      },
      {
        id: "r1",
        at,
        kind: "response",
        text: "![First][chart]",
        state: "complete",
      },
      {
        id: "r2",
        at,
        kind: "response",
        text: "![Second](second.png)\n\n![Duplicate](second.png)\n\n![Outside](../outside.png)\n\n[chart]: first.png",
        state: "complete",
      },
    ],
  });
  vi.spyOn(client, "readLocalImage").mockImplementation(async (_chat, path) => {
    if (path === "first.png" || path === "second.png")
      return "data:image/png;base64,aW1hZ2U=";
    throw new Error("The image is outside the Chat folder");
  });
  await openChat("Inspector conversation", 1600);
  fireEvent.click(await screen.findByRole("button", { name: "Open First" }));

  // The Tabs panel has no previous/next strip; the merged reply's links must
  // still resolve to their own images and open as tabs.
  const panel = await screen.findByRole("complementary", { name: "Tabs" });
  await within(panel).findByRole("tab", { name: "first.png", selected: true });
  fireEvent.click(await screen.findByRole("button", { name: "Open Second" }));
  await within(panel).findByRole("tab", {
    name: "second.png",
    selected: true,
  });
});

test("Tabs panel keeps center stream and inline Chat details live at >=480px remaining, switches tabs, and preserves rail state", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation", 1600);

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  expect(within(rail).queryByRole("tab", { name: "Changes" })).toBeNull();

  // Switch Activity filter before opening Tabs to verify rail state survives cleanly.
  await user.click(within(rail).getByRole("radio", { name: "Live" }));
  expect(
    within(rail)
      .getByRole("radio", { name: "Live" })
      .getAttribute("aria-checked"),
  ).toBe("true");

  // The row shows just the file name, and the accessible name keeps its path.
  const file = within(rail).getByRole("button", {
    name: /Open src\/storage\.rs/i,
  });
  expect(file.textContent).toBe("storage.rs+12 −4");
  await user.click(file);
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  // At 1340px layout (>= 1260px), Chat details stays visible inline alongside Tabs.
  expect(
    screen.getByRole("complementary", { name: "Chat details" }),
  ).toBeTruthy();

  // Center chat stream and composer remain visible side-by-side.
  const transcript = screen.getByRole("region", {
    name: "Inspector conversation",
  });
  expect(screen.getByRole("textbox")).toBeTruthy();

  const turnTab = within(panel).getByRole("tab", {
    name: "Turn Changes",
    selected: true,
  });
  const storageHeading = await within(panel).findByRole("heading", {
    name: "src/storage.rs",
  });
  expect(document.activeElement).toBe(storageHeading);
  await user.dblClick(turnTab);
  await user.click(
    within(transcript).getByRole("button", { name: "notes.txt" }),
  );
  expect(
    within(panel).getByRole("tab", { name: "notes.txt", selected: true }),
  ).toBeTruthy();
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/workspace\.rs/i }),
  );
  expect(
    within(panel).getByRole("tab", { name: "Turn Changes", selected: true }),
  ).toBe(turnTab);
  expect(document.activeElement).toBe(
    within(panel).getByRole("heading", { name: "src/workspace.rs" }),
  );
  expect(
    within(rail)
      .getByRole("radio", { name: "Live" })
      .getAttribute("aria-checked"),
  ).toBe("true");
});

test("Task log, Preview, and embedded Ticket share the Tabs panel without nested chat-beside seam", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation", 1600);

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(within(rail).getByRole("button", { name: /Lint the API/ }));
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  expect(
    within(panel).getByRole("tab", { name: "Lint the API", selected: true }),
  ).toBeTruthy();
  expect(await within(panel).findByText(/line 1: ok/)).toBeTruthy();

  // Also open linked ticket and verify Ticket tab renders ChatTicketPane embedded.
  await user.click(within(rail).getByRole("button", { name: /Open T-KQ29/ }));
  expect(
    within(panel).getByRole("tab", {
      name: "T-KQ29",
      selected: true,
    }),
  ).toBeTruthy();
  expect(
    panel.querySelector(".chat-beside-ticket[data-embedded]"),
  ).toBeTruthy();
  await waitFor(() =>
    expect(within(panel).getByRole("heading", { name: "T-KQ29" })).toBeTruthy(),
  );
});

test("docked Task log preserves Details Tasks radio filter when reopening Details", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  // At 1040px, opening Tabs pushes remaining width < 480px so Details docks into popover.
  await openChat("Inspector conversation", 1040);
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(within(rail).getByRole("radio", { name: "Tasks" }));
  const task = within(rail).getByRole("button", { name: /Build the docs/ });
  task.focus();
  await user.keyboard("{Enter}");
  const panel = await screen.findByRole("complementary", { name: "Tabs" });
  expect(
    within(panel).getByRole("tab", { name: "Build the docs", selected: true }),
  ).toBeTruthy();
  await user.click(screen.getByRole("button", { name: /^Details/ }));
  const dialog = await screen.findByRole("dialog", { name: "Details" });
  expect(
    (await within(dialog).findByRole("radio", { name: "Tasks" })).getAttribute(
      "aria-checked",
    ),
  ).toBe("true");
  await user.keyboard("{Escape}");
  await user.click(
    within(panel).getByRole("button", { name: "Close Build the docs" }),
  );
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  const details = screen.getByRole("button", { name: /^Details/ });
  expect(details.getAttribute("aria-haspopup")).toBeNull();
  if (details.getAttribute("aria-expanded") === "false")
    await user.click(details);
  const restoredRail = screen.getByRole("complementary", {
    name: "Chat details",
  });
  expect(
    within(restoredRail).getByRole("radio", { name: "Tasks", checked: true }),
  ).toBeTruthy();
});

test("Maximize hides center stream with inert, shares live draft in floating composer pill, and Escape restores", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation", 1600);

  const composer = screen.getByRole("textbox") as HTMLTextAreaElement;
  composer.focus();
  await user.keyboard("Draft before maximize");
  expect(composer.value).toBe("Draft before maximize");

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  const centerPane = screen.getByRole("region", {
    name: "Inspector conversation",
  });
  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );

  const layout = document.querySelector(".chat-layout")!;
  expect(layout.hasAttribute("data-inspector-maximized")).toBe(true);
  expect(centerPane.hasAttribute("inert")).toBe(true);

  const pill = inspector.querySelector(
    ".floating-composer-pill",
  ) as HTMLElement;
  expect(pill).toBeTruthy();
  const floatingBox = within(pill).getByRole("textbox") as HTMLTextAreaElement;
  expect(floatingBox.value).toBe("Draft before maximize");
  floatingBox.focus();
  floatingBox.setSelectionRange(
    floatingBox.value.length,
    floatingBox.value.length,
  );
  await user.keyboard(" + more");

  // Escape restores side-by-side inspector and keeps edited draft in center composer.
  fireEvent.keyDown(floatingBox, { key: "Escape" });
  expect(layout.hasAttribute("data-inspector-maximized")).toBe(false);
  expect(centerPane.hasAttribute("inert")).toBe(false);
  expect((screen.getByRole("textbox") as HTMLTextAreaElement).value).toBe(
    "Draft before maximize + more",
  );
});

test("the small composer over a maximized inspector hands off as the main one does", async () => {
  const user = userEvent.setup();
  const { client } = setup(inspectorChat());
  const sendHandover = vi.spyOn(client, "sendHandover");
  const send = vi.spyOn(client, "send");
  await openChat("Inspector conversation", 1600);
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", { name: "Tabs" });
  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );
  const choices = await client.handoverChoices!("chat-insp");
  act(() =>
    pickHandover(client, "chat-insp", choices.agents[0]!.to, choices.from),
  );

  const pill = within(
    inspector.querySelector<HTMLElement>(".floating-composer-pill")!,
  );
  expect(await pill.findByText(/takes over with this message/)).toBeTruthy();
  const box = pill.getByRole<HTMLTextAreaElement>("textbox");
  fireEvent.change(box, { target: { value: "Check the retry." } });
  fireEvent.keyDown(box, { key: "Enter" });

  await waitFor(() => expect(sendHandover).toHaveBeenCalledTimes(1));
  expect(sendHandover.mock.calls[0]![0]).toMatchObject({
    text: "Check the retry.",
    to: { agent_id: "mock-reviewer" },
  });
  expect(send).not.toHaveBeenCalled();
});

test.each(["Reviewer", "Codex"])(
  "the Full access alert in a maximized inspector names %s",
  async (recipient) => {
    const user = userEvent.setup();
    const { client } = setup(inspectorChat());
    await openChat("Inspector conversation", 1600);
    const rail = await screen.findByRole("complementary", {
      name: "Chat details",
    });
    await user.click(
      within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
    );
    const inspector = await screen.findByRole("complementary", {
      name: "Tabs",
    });
    await user.click(
      within(inspector).getByRole("button", { name: "Expand Tabs" }),
    );

    const choices = await client.handoverChoices!("chat-insp");
    const plain = recipient === "Codex";
    const from = plain ? { ...choices.from, agent: undefined } : choices.from;
    const to = plain
      ? { ...choices.harnesses[0]!.to, agent: undefined }
      : choices.agents[0]!.to;
    act(() => pickHandover(client, "chat-insp", to, from));

    const pill = within(
      inspector.querySelector<HTMLElement>(".floating-composer-pill")!,
    );
    const normalPermission = plain ? "Codex settings" : "Ask before edits";
    const permission = await pill.findByRole("button", {
      name: new RegExp(`^Permissions: ${normalPermission}`),
    });
    fireEvent.keyDown(permission, { key: "Enter" });
    fireEvent.click(
      await screen.findByRole("menuitemradio", { name: /^Full access/ }),
    );
    const alert = await screen.findByRole("alertdialog", {
      name: "Allow full access?",
    });
    expect
      .soft(alert.textContent)
      .toContain(
        `${recipient} could change files and run commands without asking`,
      );
    fireEvent.click(
      within(alert).getByRole("button", { name: "Allow full access" }),
    );
    expect(
      await pill.findByRole("button", { name: /^Permissions: Full access/ }),
    ).toBeTruthy();

    // Even on the same Harness, the next destination needs its own approval.
    const other = { ...to, agent: choices.agents[1]!.to.agent };
    act(() => pickHandover(client, "chat-insp", other, from));
    expect(
      await pill.findByRole("button", {
        name: new RegExp(`^Permissions: ${normalPermission}`),
      }),
    ).toBeTruthy();
  },
);

test.each([false, true])(
  "a maximized Artifact inspector keeps the unsent draft during recovery (can restore: %s)",
  async (canRestore) => {
    const user = userEvent.setup();
    const base = inspectorChat();
    const account = {
      id: "5f812f5e-72d6-4dd4-b09a-7c255ed67411",
      name: "Work",
      ...(canRestore && { can_restore: true }),
    };
    const { client } = setup({
      ...base,
      chat: {
        ...base.chat,
        harness: { id: "codex", name: "Codex" },
        codex_account: account,
      },
    });
    vi.spyOn(client, "codexAccountReady").mockResolvedValue(null);
    vi.spyOn(client, "signInToCodex").mockResolvedValue("signed_in");
    const send = vi.spyOn(client, "send");
    await openChat("Inspector conversation", 1600);
    const composer = screen.getByRole("textbox");
    fireEvent.change(composer, { target: { value: "Keep my draft" } });
    const accountStatus = canRestore
      ? "Work is missing on this device"
      : "Work was removed";
    await screen.findByText(accountStatus);

    const rail = await screen.findByRole("complementary", {
      name: "Chat details",
    });
    await user.click(
      within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
    );
    const inspector = within(
      await screen.findByRole("complementary", { name: "Tabs" }),
    );
    await user.click(inspector.getByRole("button", { name: "Expand Tabs" }));
    const floatingBox = inspector.getByRole("textbox");
    expect(inspector.getByRole("button", { name: "Send" })).toHaveProperty(
      "disabled",
      true,
    );
    expect(inspector.getByText(accountStatus)).toBeTruthy();
    expect(inspector.getByRole("button", { name: "New Chat" })).toBeTruthy();
    fireEvent.keyDown(floatingBox, { key: "Enter" });
    expect(send).not.toHaveBeenCalled();
    const restore = inspector.queryByRole("button", {
      name: "Restore account",
    });
    if (canRestore) {
      restore!.focus();
      await user.keyboard("{Enter}");
      await waitFor(() => expect(document.activeElement).toBe(floatingBox));
    } else {
      expect(restore).toBeNull();
    }
    expect(floatingBox).toHaveProperty("value", "Keep my draft");
  },
);

test("a maximized Artifact inspector offers skills from its Chat's named Codex account", async () => {
  const user = userEvent.setup();
  const base = inspectorChat();
  const account = { id: "5f812f5e-72d6-4dd4-b09a-7c255ed67411", name: "Work" };
  const { client } = setup({
    ...base,
    chat: {
      ...base.chat,
      harness: { id: "codex", name: "Codex" },
      codex_account: account,
    },
  });
  const skills = vi
    .spyOn(client, "harnessSkills")
    .mockImplementation(async (_harness, _folder, accountId) =>
      accountId === account.id
        ? [{ name: "work-skill", description: "Work account skill" }]
        : [{ name: "system-skill", description: "System login skill" }],
    );
  await openChat("Inspector conversation", 1600);

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );
  const box = within(inspector).getByRole<HTMLTextAreaElement>("textbox");
  expect(within(inspector).getByText("Account: Work")).toBeTruthy();
  fireEvent.change(box, { target: { value: "$" } });
  expect(box.value).toBe("$");
  await waitFor(() =>
    expect(skills).toHaveBeenCalledWith(
      "codex",
      base.chat.folder.path,
      account.id,
    ),
  );

  expect(
    await within(inspector).findByRole("option", { name: /\$work-skill/ }),
  ).toBeTruthy();
  expect(
    within(inspector).queryByRole("option", { name: /\$system-skill/ }),
  ).toBeNull();
});

test("opening Tabs folds the Chats list to a rail, stays mounted across resizes, and closing Tabs restores the list", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  const { workspace, layout } = await openChat("Inspector conversation", 1600);

  // At 1600px workspace, Chats list and inline Details stay open while Tabs is closed.
  expect(
    screen.getByRole("button", { name: "Collapse Chat list" }),
  ).toBeTruthy();
  const composer = screen.getByRole("textbox") as HTMLTextAreaElement;
  composer.focus();
  await user.keyboard("Keep across resizes");
  expect(composer.value).toBe("Keep across resizes");

  // Opening a reference opens the right Tabs panel and folds Chats list to its 48px rail.
  await user.click(
    within(
      screen.getByRole("region", { name: "Inspector conversation" }),
    ).getByRole("button", { name: "notes.txt" }),
  );
  await screen.findByRole("complementary", { name: "Tabs" });
  expect(
    await screen.findByRole("button", { name: "Expand Chat list" }),
  ).toBeTruthy();

  // Across narrower workspace sizes, the Tabs panel remains docked and preserves draft.
  resize(workspace, 1040);
  if (layout) resize(layout, 992);
  expect(
    await screen.findByRole("complementary", { name: "Tabs" }),
  ).toBeTruthy();

  resize(workspace, 784);
  if (layout) resize(layout, 736);
  expect(
    await screen.findByRole("complementary", { name: "Tabs" }),
  ).toBeTruthy();

  resize(workspace, 480);
  if (layout) resize(layout, 480);
  expect(
    await screen.findByRole("complementary", { name: "Tabs" }),
  ).toBeTruthy();
  expect(composer.value).toBe("Keep across resizes");

  // Resize back to 1600px and close Tabs via header toggle: list restores expanded!
  resize(workspace, 1600);
  if (layout) resize(layout, 1340);
  await screen.findByRole("complementary", { name: "Tabs" });
  await user.click(screen.getByRole("button", { name: "Tabs", pressed: true }));
  await waitFor(() =>
    expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull(),
  );
  await waitFor(() =>
    expect(
      screen.getByRole("button", { name: "Collapse Chat list" }),
    ).toBeTruthy(),
  );
  expect(composer.value).toBe("Keep across resizes");
});

test("maximized Escape does not cancel a running turn until inspector is restored", async () => {
  const base = chatState({
    id: "chat-live",
    title: "Live build",
    activity: "working",
    has_composer: true,
  });
  const liveMock: MockChat = {
    chat: base,
    items: [
      {
        id: "files-live",
        kind: "files",
        turn_id: "t-live",
        state: "ended",
        at: "2026-12-08T12:00:00Z",
        files: [
          {
            path: "src/lib.rs",
            open_path: "src/lib.rs",
            kind: "modified",
            confirmed: true,
          },
        ],
      },
    ],
  };
  const { client } = setup(liveMock);
  const stop = vi.spyOn(client, "stop").mockResolvedValue();
  const user = userEvent.setup();
  await openChat("Live build");

  const showBtn = screen.queryByRole("button", { name: /^Details/ });
  if (
    showBtn &&
    !screen.queryByRole("complementary", { name: "Chat details" })
  ) {
    fireEvent.click(showBtn);
  }
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/lib\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );
  const pillBox = within(
    inspector.querySelector(".floating-composer-pill") as HTMLElement,
  ).getByRole("textbox");
  pillBox.focus();
  fireEvent.keyDown(pillBox, { key: "Escape" });

  expect(stop).not.toHaveBeenCalled();
  expect(
    document
      .querySelector(".chat-layout")
      ?.hasAttribute("data-inspector-maximized"),
  ).toBe(false);
});

test("modified Enter in the empty floating composer steers the first eligible queued message", async () => {
  const user = userEvent.setup();
  const mock = inspectorChat();
  mock.chat = {
    ...mock.chat,
    activity: "working",
    turn_running: true,
    steering: { available: true, images_refused: false },
    queue: [
      { id: "command", text: "/compact" },
      { id: "follow-up", text: "Also review the migration" },
    ],
  };
  const { client } = setup(mock);
  const steer = vi.spyOn(client, "sendQueuedNow");
  await openChat("Inspector conversation", 1600);

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );
  const composer = within(inspector).getByRole("textbox");
  fireEvent.keyDown(composer, { key: "Enter", ctrlKey: true });

  expect(steer).toHaveBeenCalledExactlyOnceWith("chat-insp", "follow-up");
  await waitFor(async () =>
    expect((await client.openChat("chat-insp")).chat.queue).toEqual([
      { id: "command", text: "/compact" },
    ]),
  );
});

test("preserves the selected file tab and scroll offset across 1600 <-> 784 <-> 480 resizes", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  const { workspace, layout } = await openChat("Inspector conversation", 1600);

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  let inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });

  // Switch from diff to notes.txt reader and scroll.
  await user.click(
    within(
      screen.getByRole("region", { name: "Inspector conversation" }),
    ).getByRole("button", { name: "notes.txt" }),
  );
  await within(inspector).findByText("Side-by-side attachment preview");

  const scrollBox = inspector.querySelector(
    ".tabs-body [data-tab-stage-active] .attachment-preview-stage",
  ) as HTMLElement;
  Object.defineProperty(scrollBox, "scrollTop", {
    configurable: true,
    writable: true,
    value: 140,
  });
  fireEvent.scroll(scrollBox);

  // Resize across 784px -> 480px and verify tab selection and scroll survive.
  resize(workspace, 784);
  if (layout) resize(layout, 736);
  inspector = await screen.findByRole("complementary", { name: "Tabs" });
  expect(
    within(inspector).getByRole("tab", { name: "notes.txt", selected: true }),
  ).toBeTruthy();
  const narrowScroll = inspector.querySelector(
    ".tabs-body [data-tab-stage-active] .attachment-preview-stage",
  ) as HTMLElement;
  expect(narrowScroll.scrollTop).toBe(140);

  resize(workspace, 480);
  if (layout) resize(layout, 480);
  inspector = await screen.findByRole("complementary", { name: "Tabs" });
  expect(
    within(inspector).getByRole("tab", { name: "notes.txt", selected: true }),
  ).toBeTruthy();

  // Resize back to 1600px: the reader and scroll position remain intact.
  resize(workspace, 1600);
  if (layout) resize(layout, 1340);
  inspector = await screen.findByRole("complementary", { name: "Tabs" });
  expect(
    within(inspector).getByRole("tab", { name: "notes.txt", selected: true }),
  ).toBeTruthy();
  const restoredScroll = inspector.querySelector(
    ".tabs-body [data-tab-stage-active] .attachment-preview-stage",
  ) as HTMLElement;
  expect(restoredScroll.scrollTop).toBe(140);
});

test("re-clicking an already-active artifact from transcript while viewing Ticket switches back to that artifact", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation", 1600);

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(within(rail).getByRole("button", { name: /Open T-KQ29/ }));
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  expect(
    within(inspector).getByRole("tab", { name: "T-KQ29", selected: true }),
  ).toBeTruthy();

  // Open notes.txt -> activates notes.txt tab, then manually switch back to T-KQ29 Ticket tab.
  const conversation = screen.getByRole("region", {
    name: "Inspector conversation",
  });
  const notesBtn = within(conversation).getByRole("button", {
    name: "notes.txt",
  });
  await user.click(notesBtn);
  expect(
    within(inspector).getByRole("tab", { name: "notes.txt", selected: true }),
  ).toBeTruthy();

  const ticketTab = within(inspector).getByRole("tab", { name: "T-KQ29" });
  fireEvent.click(ticketTab);
  expect(
    within(inspector).getByRole("tab", { name: "T-KQ29", selected: true }),
  ).toBeTruthy();

  // Re-click the already-open notes.txt artifact: active tab switches back to notes.txt!
  await user.click(notesBtn);
  expect(
    within(inspector).getByRole("tab", { name: "notes.txt", selected: true }),
  ).toBeTruthy();
  expect(
    await within(inspector).findByText("Side-by-side attachment preview"),
  ).toBeTruthy();

  // ArrowLeft from notes.txt moves focus to T-KQ29, and Enter activates it.
  const notesTab = within(inspector).getByRole("tab", { name: "notes.txt" });
  notesTab.focus();
  await user.keyboard("{ArrowLeft}");
  expect(document.activeElement).toBe(
    within(inspector).getByRole("tab", { name: "T-KQ29" }),
  );
  await user.keyboard("{Enter}");
  expect(
    within(inspector).getByRole("tab", { name: "T-KQ29", selected: true }),
  ).toBeTruthy();
});

test("the floating composer sends Builder's answer while Reviewer waits", async () => {
  const base = inspectorChat();
  const handover = handoverSituation("queued", {
    to: {
      ...SITUATION_PARTIES.security,
      agent: SITUATION_PARTIES.reviewer.agent,
    },
  });
  const { client } = setup({
    chat: {
      ...base.chat,
      harness: SITUATION_PARTIES.builder.harness,
      activity: "waiting",
      turn_running: true,
      handover,
    },
    items: [
      ...(base.items ?? []),
      {
        id: "req-question",
        kind: "request",
        request: "question",
        title: "Builder asks what to do when Redis is unreachable",
        options: [{ id: "open", label: "Fail open" }],
        free_text: true,
        state: "pending",
        at: "2026-12-08T12:00:00Z",
      },
    ],
  });
  const answer = vi.spyOn(client, "answer");
  const queue = vi.spyOn(client, "queue");
  const send = vi.spyOn(client, "send");
  const sendHandover = vi.spyOn(client, "sendHandover");
  const user = userEvent.setup();
  await openChat("Inspector conversation", 1600);
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", { name: "Tabs" });
  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );
  const floating = within(
    inspector.querySelector<HTMLElement>(".floating-composer-pill")!,
  );
  const box = floating.getByRole("textbox") as HTMLTextAreaElement;
  const text = "Wait up to ten seconds";
  expect(box.placeholder).toBe("Answer, or pick above");
  box.focus();
  await user.keyboard(text);
  expect(floating.getByRole("button", { name: "Send" })).toHaveProperty(
    "disabled",
    false,
  );
  expect(
    floating.getByText("Reviewer takes over after this turn"),
  ).toBeTruthy();
  expect(
    within(floating.getByRole("group", { name: "Harness settings" })).getByRole(
      "button",
      { name: /^Codex/ },
    ),
  ).toBeTruthy();
  await user.keyboard("{Enter}");

  await waitFor(() =>
    expect(answer).toHaveBeenCalledExactlyOnceWith(
      "chat-insp",
      "req-question",
      { text },
    ),
  );
  expect(queue).not.toHaveBeenCalled();
  expect(send).not.toHaveBeenCalled();
  expect(sendHandover).not.toHaveBeenCalled();
  expect((await client.openChat("chat-insp")).chat.queue).toEqual([]);
  await waitFor(() => expect(box.placeholder).toBe("Reply to Reviewer…"));
  expect(box.getAttribute("aria-label")).toBe("Reply to Reviewer…");
  expect(
    floating.getByText("Reviewer takes over after this turn"),
  ).toBeTruthy();
  expect(
    within(floating.getByRole("group", { name: "Harness settings" })).getByRole(
      "button",
      { name: /^Claude Code/ },
    ),
  ).toBeTruthy();
});

test("floating composer pill sits in non-overlapping dock, reflects answering state, surfaces failures, and hides inside a sub-agent", async () => {
  const base = inspectorChat();
  const chatWithQuestion: MockChat = {
    ...base,
    chat: {
      ...base.chat,
      activity: "waiting",
      turn_running: true,
    },
    items: [
      ...(base.items ?? []),
      {
        id: "req-question",
        kind: "request",
        request: "question",
        turn_id: "t1",
        owner: null,
        title: "Preferred database engine?",
        options: [{ id: "pg", label: "Postgres" }],
        free_text: true,
        state: "pending",
        at: "2026-12-08T12:00:00Z",
      },
    ],
  };
  const { client } = setup(chatWithQuestion);
  const answerSpy = vi
    .spyOn(client, "answer")
    .mockRejectedValueOnce(new Error("Answer refused"));
  const stopSpy = vi
    .spyOn(client, "stop")
    .mockRejectedValueOnce(new Error("Stop refused"));
  const user = userEvent.setup();
  await openChat("Inspector conversation", 1600);

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );

  // Dock sits outside tabpanel stage so pill never overlaps stage content.
  const dock = inspector.querySelector(".inspect-floating-dock") as HTMLElement;
  expect(dock).toBeTruthy();
  const changesStage = within(inspector).getByRole("region", {
    name: "Recorded file changes",
  });
  expect(within(changesStage).queryByRole("textbox")).toBeNull();
  const pill = within(dock)
    .getByRole("textbox")
    .closest(".floating-composer-pill") as HTMLElement;
  expect(pill).toBeTruthy();

  // Reflects live answering state from Conversation bridge.
  const pillInput = within(pill).getByRole("textbox") as HTMLTextAreaElement;
  expect(pillInput.placeholder).toMatch(/Answer|other/i);
  pillInput.focus();
  await user.keyboard("SQLite");
  expect(pillInput.value).toBe("SQLite");
  const sendButton = within(pill).getByRole("button", {
    name: "Send",
  }) as HTMLButtonElement;
  expect(sendButton.disabled).toBe(false);
  fireEvent.click(sendButton);
  await waitFor(() =>
    expect(answerSpy).toHaveBeenCalledWith("chat-insp", "req-question", {
      text: "SQLite",
    }),
  );
  expect(await within(pill).findByRole("alert")).toBeTruthy();

  // Stop refusal surfaces compact FailureAlert locally in the pill rather than hiding behind inert.
  await user.click(within(pill).getByRole("button", { name: /Stop/i }));
  expect(stopSpy).toHaveBeenCalledWith("chat-insp");
  expect(within(pill).getByRole("alert").textContent).toMatch(
    /Couldn(?:'|’)t stop the turn/i,
  );

  // Un-maximize, navigate into a sub-agent, then re-maximize: Main Chat floating composer must stay hidden.
  await user.click(
    within(inspector).getByRole("button", { name: "Restore layout" }),
  );
  const railAgain = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(railAgain).getByRole("button", {
      name: /^Check limiter test coverage/i,
    }),
  );
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  const railInSubAgent = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  expect(
    within(railInSubAgent).queryByRole("button", {
      name: /Open src\/storage\.rs/i,
    }),
  ).toBeNull();
  const subTabsToggle = within(
    document.querySelector("[data-chat-header]") as HTMLElement,
  ).getByRole("button", { name: /^Tabs/ });
  if (subTabsToggle.getAttribute("aria-pressed") === "false") {
    await user.click(subTabsToggle);
  }
  const subInspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  const turnTabInSub = within(subInspector).getByRole("tab", {
    name: "Turn Changes",
  });
  await user.click(turnTabInSub);
  await user.click(
    within(subInspector).getByRole("button", { name: "Expand Tabs" }),
  );
  expect(subInspector.querySelector(".floating-composer-pill")).toBeNull();
});

test("desktop Escape steps cleanly through maximize and exempts editable inputs inside Tabs panel", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation", 1600);

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  const fileRow = within(rail).getByRole("button", {
    name: /Open src\/storage\.rs/i,
  });
  await user.click(fileRow);
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });

  // Escape inside an editable input inside Tabs must NOT un-maximize or close.
  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );
  const editable = document.createElement("input");
  within(inspector)
    .getByRole("region", { name: "Recorded file changes" })
    .appendChild(editable);
  editable.focus();
  fireEvent.keyDown(editable, { key: "Escape" });
  expect(
    document
      .querySelector(".chat-layout")
      ?.hasAttribute("data-inspector-maximized"),
  ).toBe(true);
  editable.remove();

  // Press Escape from inside Tabs: restores expand while keeping Tabs open and inline Chat details mounted.
  const turnTab = within(inspector).getByRole("tab", {
    name: "Turn Changes",
  });
  turnTab.focus();
  fireEvent.keyDown(turnTab, { key: "Escape" });
  expect(
    document
      .querySelector(".chat-layout")
      ?.hasAttribute("data-inspector-maximized"),
  ).toBe(false);
  expect(screen.getByRole("complementary", { name: "Tabs" })).toBeTruthy();
  expect(
    screen.getByRole("complementary", { name: "Chat details" }),
  ).toBeTruthy();
});

test("chats.css enforces coarse-pointer 44px hit targets, flat L2+ padding, and non-overlapping floating dock", () => {
  const css = readFileSync(join(__dirname, "chats.css"), "utf8");
  expect(css).toMatch(
    /@media \(pointer: coarse\) \{[\s\S]*?\.inspect-tabs \{\s*height: auto;\s*min-height: 44px;/,
  );
  expect(css).toMatch(
    /\.inspect-tab \{\s*min-width: 44px;\s*justify-content: center;/,
  );
  expect(css).toMatch(
    /\[data-chat-rail\] \.rail-row-more,[\s\S]*?min-height: 44px;/,
  );
  expect(css).toMatch(
    /\[data-chat-rail\] \.rail-tab-quiet \{\s*min-width: 44px;\s*justify-content: center;/,
  );
  expect(css).toMatch(
    /\[data-chat-rail\] \.rail-sublist \.rail-row \{[^}]*padding-inline-start: 24px;/,
  );
  expect(css).toMatch(
    /\.inspect-floating-dock \{\s*display: flex;\s*flex: none;\s*justify-content: center;/,
  );
});

test("closing the last tab restores the inline Chat details and its File opener", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation", 1600);
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  const file = within(rail).getByRole("button", { name: /notes\.txt/i });
  await user.click(file);
  const panel = await screen.findByRole("complementary", { name: "Tabs" });
  await user.click(
    within(panel).getByRole("button", { name: "Close notes.txt" }),
  );
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  expect(screen.getByRole("complementary", { name: "Chat details" })).toBe(
    rail,
  );
  await waitFor(() => expect(document.activeElement).toBe(file));
  await user.keyboard("{Enter}");
  expect(
    screen.getByRole("tab", { name: "notes.txt", selected: true }),
  ).toBeTruthy();
});

test.each(["notes.txt", "T-KQ29"])(
  "switching to another tab (%s) at narrow width keeps an unsaved Changes comment",
  async (target) => {
    const user = userEvent.setup();
    setup(inspectorChat());
    const { workspace, layout } = await openChat(
      "Inspector conversation",
      1600,
    );
    await openStepDiff(user, "storage.rs");
    const panel = await screen.findByRole("complementary", { name: "Tabs" });
    await user.dblClick(within(panel).getByRole("tab", { name: "storage.rs" }));

    resize(workspace, 784);
    if (layout) resize(layout, 736);
    await user.click(
      await within(panel).findByRole("button", {
        name: "Add review comment on line 2",
      }),
    );
    const name = "Review comment for line 2";
    await user.type(
      within(panel).getByRole("textbox", { name }),
      "Check this line",
    );

    if (target === "notes.txt") {
      await user.click(
        within(
          screen.getByRole("region", { name: "Inspector conversation" }),
        ).getByRole("button", { name: "notes.txt" }),
      );
      await within(panel).findByRole("tab", {
        name: "notes.txt",
        selected: true,
      });
    } else {
      await user.click(screen.getByRole("button", { name: /Details/i }));
      const popover = await screen.findByRole("dialog", { name: "Details" });
      await user.click(
        within(popover).getByRole("button", { name: /Open T-KQ29/ }),
      );
      await within(panel).findByRole("tab", {
        name: "T-KQ29",
        selected: true,
      });
    }

    await user.click(within(panel).getByRole("tab", { name: "storage.rs" }));
    const input = await within(panel).findByRole<HTMLTextAreaElement>(
      "textbox",
      { name },
    );
    expect(input.value).toBe("Check this line");
  },
);

test.each([
  { id: "codex", name: "Codex" },
  { id: "claude", name: "Claude Code" },
  { id: "antigravity", name: "Antigravity" },
])(
  "two line comments wait across tabs and reach the $name Chat with their original lines",
  async (harness) => {
    const user = userEvent.setup();
    const chat = inspectorChat();
    const { client } = setup({ ...chat, chat: { ...chat.chat, harness } });
    const sendSpy = vi.spyOn(client, "send");
    const queueSpy = vi.spyOn(client, "queue");
    await openChat("Inspector conversation", 1600);

    const composer = screen.getByRole("textbox") as HTMLTextAreaElement;
    composer.focus();
    await user.keyboard("Keep existing note");
    expect(composer.value).toBe("Keep existing note");

    await openStepDiff(user, "storage.rs");
    const inspector = await screen.findByRole("complementary", {
      name: "Tabs",
    });
    await user.dblClick(
      within(inspector).getByRole("tab", { name: "storage.rs" }),
    );
    expect(inspector.querySelector(".inspect-footer")).toBeNull();

    // Add comment on line 2 of src/storage.rs.
    const storageGutter = await within(inspector).findByRole("button", {
      name: "Add review comment on line 2",
    });
    await user.click(storageGutter);
    const storageInput = within(inspector).getByRole("textbox", {
      name: "Review comment for line 2",
    }) as HTMLTextAreaElement;
    expect(document.activeElement).toBe(storageInput);
    await user.keyboard("Check WAL pragma error handling.");
    expect(storageInput.value).toBe("Check WAL pragma error handling.");
    const addBtn = within(inspector).getByRole("button", {
      name: "Add to chat",
    }) as HTMLButtonElement;
    expect(addBtn.disabled).toBe(false);
    fireEvent.click(addBtn);
    expect(inspector.querySelector(".diff-comment-draft")).toBeNull();
    expect(screen.getByText("Check WAL pragma error handling.")).toBeTruthy();

    // Open the workspace Step's full diff as a second kept tab and add a comment.
    await openStepDiff(user, "workspace.rs");
    await user.dblClick(
      within(inspector).getByRole("tab", { name: "workspace.rs" }),
    );
    const workspaceGutter = await within(inspector).findByRole("button", {
      name: "Add review comment on line 1",
    });
    await user.click(workspaceGutter);
    const workspaceInput = within(inspector).getByRole("textbox", {
      name: "Review comment for line 1",
    }) as HTMLTextAreaElement;
    workspaceInput.focus();
    await user.keyboard("Document workspace invariant.");
    fireEvent.click(
      within(inspector).getByRole("button", { name: "Add to chat" }),
    );
    // The two comments stay in the Composer when the preview changes.
    await user.click(
      within(
        screen.getByRole("region", { name: "Inspector conversation" }),
      ).getByRole("button", { name: "notes.txt" }),
    );
    await user.click(
      within(inspector).getByRole("tab", { name: "storage.rs" }),
    );
    expect(screen.getByText("Check WAL pragma error handling.")).toBeTruthy();
    expect(screen.getByText("Document workspace invariant.")).toBeTruthy();
    expect(composer.value).toBe("Keep existing note");
    expect(sendSpy).not.toHaveBeenCalled();
    expect(queueSpy).not.toHaveBeenCalled();

    await user.click(
      screen.getByRole("button", { name: "Edit comment for src/storage.rs:2" }),
    );
    const edit = screen.getByRole("textbox", {
      name: "Edit comment for src/storage.rs:2",
    });
    await user.clear(edit);
    await user.type(edit, "Handle pragma errors.");
    await user.click(screen.getByRole("button", { name: "Save" }));
    await user.clear(composer);
    const verify = vi
      .spyOn(client, "validateLineComments")
      .mockRejectedValueOnce(
        new ChatError(
          "failed",
          "The source for the comment on src/storage.rs:2 changed. Reopen it and add the comment again, or remove the comment.",
        ),
      );
    await user.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByText(
      /source for the comment on src\/storage\.rs:2 changed/i,
    );
    expect(sendSpy).not.toHaveBeenCalled();
    expect(screen.getByText("Handle pragma errors.")).toBeTruthy();
    expect(screen.getByText("Document workspace invariant.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(sendSpy).toHaveBeenCalledTimes(1));
    expect(verify).toHaveBeenLastCalledWith(
      chat.chat.id,
      [
        expect.objectContaining({
          location: expect.objectContaining({
            path: "src/storage.rs",
            line: 2,
          }),
          lineText: "  // updated src/storage.rs",
        }),
        expect.objectContaining({
          location: expect.objectContaining({
            path: "src/workspace.rs",
            line: 1,
          }),
          lineText: "fn main() {",
        }),
      ],
      undefined,
    );
    expect(sendSpy.mock.calls[0]?.[1]).toBe(
      [
        "> From src/storage.rs:2:",
        "> Line text:   // updated src/storage.rs",
        ">",
        "> Comment:",
        "> Handle pragma errors.",
        "",
        "> From src/workspace.rs:1:",
        "> Line text: fn main() {",
        ">",
        "> Comment:",
        "> Document workspace invariant.",
      ].join("\n"),
    );
    expect(screen.queryByText("Handle pragma errors.")).toBeNull();
  },
);

test("Remove clears a pending comment, adding in maximized Tabs focuses the floating pill, and Escape closes only the open draft across modes", async () => {
  const user = userEvent.setup();
  const { client } = setup(inspectorChat());
  const sendSpy = vi.spyOn(client, "send");
  const { workspace, layout } = await openChat("Inspector conversation", 1600);

  await openStepDiff(user, "storage.rs");
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });

  // Open a draft in side-by-side mode and press Escape on Cancel button: stays in Tabs panel.
  const gutter1 = await within(inspector).findByRole("button", {
    name: "Add review comment on line 1",
  });
  await user.click(gutter1);
  const cancelBtn = within(inspector).getByRole("button", { name: "Cancel" });
  cancelBtn.focus();
  fireEvent.keyDown(cancelBtn, { key: "Escape" });
  expect(inspector.querySelector(".diff-comment-draft")).toBeNull();
  expect(document.activeElement).toBe(gutter1);
  expect(screen.getByRole("complementary", { name: "Tabs" })).toBeTruthy();

  // Removing one comment clears it from the Composer.
  await user.click(gutter1);
  await user.type(
    within(inspector).getByRole("textbox", {
      name: "Review comment for line 1",
    }),
    "Temporary note",
  );
  await user.click(
    within(inspector).getByRole("button", { name: "Add to chat" }),
  );
  await user.click(
    screen.getByRole("button", { name: "Remove comment for src/storage.rs:1" }),
  );
  expect(screen.queryByText("Temporary note")).toBeNull();

  // Escape returns to its trigger in expanded Tabs.
  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );
  const layoutEl = document.querySelector(".chat-layout")!;
  expect(layoutEl.hasAttribute("data-inspector-maximized")).toBe(true);

  await user.click(gutter1);
  const maxDraftBox = within(inspector).getByRole("textbox", {
    name: "Review comment for line 1",
  });
  fireEvent.keyDown(maxDraftBox, { key: "Escape" });
  expect(layoutEl.hasAttribute("data-inspector-maximized")).toBe(true);
  expect(inspector.querySelector(".diff-comment-draft")).toBeNull();
  expect(document.activeElement).toBe(gutter1);

  await user.click(gutter1);
  within(inspector)
    .getByRole("textbox", { name: "Review comment for line 1" })
    .focus();
  await user.keyboard("Maximized review note");
  fireEvent.click(
    within(inspector).getByRole("button", { name: "Add to chat" }),
  );

  const dock = inspector.querySelector(".inspect-floating-dock") as HTMLElement;
  const pillBox = within(dock).getByRole("textbox");
  expect(sendSpy).not.toHaveBeenCalled();
  expect(document.activeElement).toBe(pillBox);
  expect(within(dock).getByText("Maximized review note")).toBeTruthy();

  // Restore expand and resize to narrow width (784px): Escape on open draft keeps Tabs open!
  await user.click(
    within(inspector).getByRole("button", { name: "Restore layout" }),
  );
  resize(workspace, 784);
  if (layout) resize(layout, 736);
  const narrowPanel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  const drawerGutter = await within(narrowPanel).findByRole("button", {
    name: "Add review comment on line 1",
  });
  await user.click(drawerGutter);
  const drawerInput = within(narrowPanel).getByRole("textbox", {
    name: "Review comment for line 1",
  });
  fireEvent.keyDown(drawerInput, { key: "Escape" });
  expect(screen.getByRole("complementary", { name: "Tabs" })).toBeTruthy();
  expect(narrowPanel.querySelector(".diff-comment-draft")).toBeNull();
  expect(document.activeElement).toBe(drawerGutter);
});

test("diff-review CSS and surface-role CSS enforce visual-only separation, 44px coarse hit targets, outline focus", () => {
  const diffCss = readFileSync(
    join(__dirname, "diff-review.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const roleCss = readFileSync(
    join(__dirname, "../../components/ui/surface-roles/chats-diff-review.css"),
    "utf8",
  ).replace(/\/\*[\s\S]*?\*\//g, "");

  expect(diffCss).toContain(
    '@import "../../components/ui/surface-roles/chats-diff-review.css";',
  );
  // surface-roles CSS is strictly visual-only (no layout/spacing/@media).
  expect(roleCss).not.toMatch(
    /(?:^|[{;])\s*(?:padding|margin|gap|display|flex|overflow|position|top|right|bottom|left|inset|width|height|min-width|max-width|min-height|max-height)(?:-[a-z-]+)?\s*:|@media/i,
  );
  expect(roleCss).toContain("background: var(--surface);");
  expect(roleCss).toContain("box-shadow: var(--shadow-border-base);");
  expect(roleCss).toContain("font-variant-numeric: tabular-nums;");

  // Layout CSS enforces outline-offset: 2px, scroll clearance, and 44px coarse targets.
  expect(diffCss).toMatch(
    /\.diff-line-add:focus-visible\s*\{[^}]*outline:\s*2px solid var\(--ring\);[^}]*outline-offset:\s*2px;/,
  );
  expect(diffCss).toMatch(
    /\.diff-review-scroller\[data-reviewable\]\s*\{[^}]*scroll-padding-bottom:\s*24px;/,
  );
  expect(diffCss).toMatch(
    /@media \(pointer: coarse\)\s*\{[\s\S]*?\.diff-line-add\s*\{[^}]*opacity:\s*1;[^}]*min-width:\s*44px;[^}]*min-height:\s*44px;/,
  );
});

test("T-AX238: Changes inspector shows persistent .git-inspect-bar, preserves Commit… draft across Escape, and commits without pushing", async () => {
  const user = userEvent.setup();
  const baseChat = inspectorChat();
  const { client } = setup({
    ...baseChat,
    chat: {
      ...baseChat.chat,
      folder: {
        ...baseChat.chat.folder,
        path: "/repo/ticketd",
        missing: false,
        managed: false,
        branch: { kind: "branch", name: "chat-7277" },
      },
    },
  });
  client.setGitStatus("chat-insp", {
    is_git_repo: true,
    branch: "chat-7277",
    detached: false,
    ahead: 1,
    behind: 0,
    dirty_count: 2,
    staged_count: 1,
    pr_url: "https://github.com/org/repo/compare/chat-7277?expand=1",
  });
  const commitSpy = vi.spyOn(client, "gitCommit");

  await openChat("Inspector conversation", 1600);
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });

  const gitBar = inspector.querySelector(".git-inspect-bar") as HTMLElement;
  await waitFor(() => {
    expect(within(gitBar).getByText("2 changed")).toBeTruthy();
  });
  expect(within(gitBar).getByText("↑1")).toBeTruthy();

  await user.click(within(gitBar).getByRole("button", { name: "Commit…" }));
  const input =
    await within(inspector).findByLabelText<HTMLTextAreaElement>(
      "Commit message",
    );
  input.focus();
  expect(document.activeElement).toBe(input);
  expect(input.disabled).toBe(false);
  expect(input.readOnly).toBe(false);
  await user.keyboard("fix: guard wal shutdown");
  expect(input.value).toBe("fix: guard wal shutdown");

  // Pressing Escape inside .git-commit-drawer closes ONLY the drawer and preserves the draft.
  fireEvent.keyDown(input, { key: "Escape" });
  await waitFor(() => {
    expect(within(inspector).queryByLabelText("Commit message")).toBeNull();
  });
  expect(screen.getByRole("complementary", { name: "Tabs" })).toBeTruthy();

  await user.click(within(gitBar).getByRole("button", { name: "Commit…" }));
  expect(
    within(inspector).getByLabelText<HTMLTextAreaElement>("Commit message")
      .value,
  ).toBe("fix: guard wal shutdown");

  await user.click(within(inspector).getByRole("button", { name: "Commit" }));
  await waitFor(() => {
    expect(commitSpy).toHaveBeenCalledWith(
      "chat-insp",
      "fix: guard wal shutdown",
    );
  });
  await within(gitBar).findByText(/^Committed /);
  expect(within(gitBar).getByText("↑2")).toBeTruthy();
  expect(within(gitBar).getByText("clean")).toBeTruthy();
});

test("maximized FloatingComposerPill renders quotes, focuses floating input instead of inert main composer, and removes or sends quotes", async () => {
  const user = userEvent.setup();
  const { client } = setup(inspectorChat());
  const sendSpy = vi
    .spyOn(client, "send")
    .mockRejectedValueOnce(
      new ChatError(
        "comment_changed",
        "The file changed while preparing to send. Open it and add the comment again.",
      ),
    );
  await openChat("Inspector conversation", 1600);

  const mainPane = document.querySelector(
    ".ticket-detail.chat-pane",
  ) as HTMLElement;
  const mainBox = within(mainPane).getByRole("textbox") as HTMLTextAreaElement;

  await openStepDiff(user, "storage.rs");
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });

  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );
  expect(mainPane.hasAttribute("inert")).toBe(true);

  const gutter2 = await within(inspector).findByRole("button", {
    name: "Add review comment on line 2",
  });
  await user.click(gutter2);
  await user.click(
    within(inspector).getByRole("button", { name: "Quote in composer" }),
  );

  const dock = inspector.querySelector(".inspect-floating-dock") as HTMLElement;
  const pill = dock.querySelector(".floating-composer-pill") as HTMLElement;
  const quotesList = within(pill).getByRole("list", { name: "Quotes" });
  expect(within(quotesList).getByText("src/storage.rs:2")).toBeTruthy();

  const pillBox = within(pill).getByRole("textbox") as HTMLTextAreaElement;
  expect(document.activeElement).toBe(pillBox);
  expect(document.activeElement).not.toBe(mainBox);

  await user.click(
    within(quotesList).getByRole("button", { name: "Remove quote" }),
  );
  expect(within(pill).queryByRole("list", { name: "Quotes" })).toBeNull();

  await user.click(gutter2);
  await user.type(
    within(inspector).getByRole("textbox", {
      name: "Review comment for line 2",
    }),
    "Handle pragma errors.",
  );
  await user.click(
    within(inspector).getByRole("button", { name: "Add to chat" }),
  );
  expect(document.activeElement).toBe(pillBox);
  await user.keyboard("Look at line 2");
  await user.click(within(pill).getByRole("button", { name: "Send" }));

  await screen.findAllByText(/The file changed while preparing to send/);
  expect(within(pill).getByText("Handle pragma errors.")).toBeTruthy();
  expect(pillBox.value).toBe("Look at line 2");
  expect(sendSpy.mock.calls[0]?.[8]).toMatchObject({
    action: "send",
    recipient: null,
    lines: [
      expect.objectContaining({
        location: expect.objectContaining({ path: "src/storage.rs", line: 2 }),
      }),
    ],
  });
  await user.click(within(pill).getByRole("button", { name: "Send" }));
  await waitFor(() => expect(sendSpy).toHaveBeenCalledTimes(2));
  expect(sendSpy.mock.calls[0]?.[1]).toContain("src/storage.rs:2");
  expect(sendSpy.mock.calls[0]?.[1]).toContain("Look at line 2");
});

test("Escape anywhere inside inspector dismisses diff draft first, then commit drawer, before restore/close, and sub-agent view disables diff review", async () => {
  const user = userEvent.setup();
  const baseChat = inspectorChat();
  const { client } = setup({
    ...baseChat,
    chat: {
      ...baseChat.chat,
      folder: {
        ...baseChat.chat.folder,
        path: "/repo/ticketd",
        missing: false,
        managed: false,
        branch: { kind: "branch", name: "chat-7277" },
      },
    },
  });
  client.setGitStatus("chat-insp", {
    is_git_repo: true,
    branch: "chat-7277",
    detached: false,
    ahead: 1,
    behind: 0,
    dirty_count: 2,
    staged_count: 1,
    pr_url: null,
  });

  const { workspace, layout } = await openChat("Inspector conversation", 1600);
  await openStepDiff(user, "storage.rs");
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });

  // Expand mode: open commit drawer first, type draft, then open diff draft, then press Escape on FloatingComposerPill.
  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );
  const commitToggle = await within(inspector).findByRole("button", {
    name: "Commit…",
  });
  await user.click(commitToggle);
  const commitInput =
    await within(inspector).findByLabelText<HTMLTextAreaElement>(
      "Commit message",
    );
  commitInput.focus();
  await user.keyboard("wip: preserve commit text");
  expect(commitInput.value).toBe("wip: preserve commit text");

  const gutter1 = await within(inspector).findByRole("button", {
    name: "Add review comment on line 1",
  });
  await user.click(gutter1);
  expect(inspector.querySelector(".diff-comment-draft")).toBeTruthy();

  const pillBox = within(
    inspector.querySelector(".floating-composer-pill") as HTMLElement,
  ).getByRole("textbox");
  pillBox.focus();

  // 1st Escape dismisses ONLY .diff-comment-draft and focuses gutter +.
  fireEvent.keyDown(pillBox, { key: "Escape" });
  expect(inspector.querySelector(".diff-comment-draft")).toBeNull();
  expect(document.activeElement).toBe(gutter1);
  expect(inspector.querySelector(".git-commit-drawer")).toBeTruthy();
  expect(
    document
      .querySelector(".chat-layout")
      ?.hasAttribute("data-inspector-maximized"),
  ).toBe(true);

  // 2nd Escape closes ONLY .git-commit-drawer, preserving draft, and focuses Commit….
  fireEvent.keyDown(gutter1, { key: "Escape" });
  expect(inspector.querySelector(".git-commit-drawer")).toBeNull();
  expect(document.activeElement).toBe(commitToggle);
  expect(
    document
      .querySelector(".chat-layout")
      ?.hasAttribute("data-inspector-maximized"),
  ).toBe(true);

  // 3rd Escape restores maximize.
  fireEvent.keyDown(commitToggle, { key: "Escape" });
  expect(
    document
      .querySelector(".chat-layout")
      ?.hasAttribute("data-inspector-maximized"),
  ).toBe(false);

  // Reopen commit drawer & verify text survived across restore, then test compact Sheet drawer Escape layering.
  await user.click(commitToggle);
  expect(
    within(inspector).getByLabelText<HTMLTextAreaElement>("Commit message")
      .value,
  ).toBe("wip: preserve commit text");

  resize(workspace, 784);
  if (layout) resize(layout, 736);
  const narrowPanel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  // Resizing keeps the Changes reader and its open commit drawer mounted.
  const drawerCommitToggle = within(narrowPanel).getByRole("button", {
    name: "Commit…",
  });
  expect(
    within(narrowPanel).getByLabelText<HTMLTextAreaElement>("Commit message")
      .value,
  ).toBe("wip: preserve commit text");
  const drawerGutter1 = await within(narrowPanel).findByRole("button", {
    name: "Add review comment on line 1",
  });
  await user.click(drawerGutter1);
  expect(narrowPanel.querySelector(".diff-comment-draft")).toBeTruthy();
  expect(narrowPanel.querySelector(".git-commit-drawer")).toBeTruthy();

  const closeTabBtn = within(narrowPanel).getByRole("button", {
    name: "Close storage.rs",
  });
  closeTabBtn.focus();

  // 1st Escape from tab close button in Tabs dismisses diff draft first and restores focus to gutter +.
  fireEvent.keyDown(closeTabBtn, { key: "Escape" });
  expect(narrowPanel.querySelector(".diff-comment-draft")).toBeNull();
  expect(document.activeElement).toBe(drawerGutter1);
  expect(narrowPanel.querySelector(".git-commit-drawer")).toBeTruthy();
  expect(screen.getByRole("complementary", { name: "Tabs" })).toBeTruthy();

  // 2nd Escape from header button in Tabs closes commit drawer next and restores focus to Commit….
  closeTabBtn.focus();
  fireEvent.keyDown(closeTabBtn, { key: "Escape" });
  expect(narrowPanel.querySelector(".git-commit-drawer")).toBeNull();
  expect(document.activeElement).toBe(drawerCommitToggle);
  expect(screen.getByRole("complementary", { name: "Tabs" })).toBeTruthy();

  // Restore desktop width, open sub-agent view from Details, and verify diff review is disabled (!view).
  resize(workspace, 1600);
  if (layout) resize(layout, 1340);
  const detailsRail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(detailsRail).getByRole("button", {
      name: /^Check limiter test coverage/i,
    }),
  );
  await screen.findByRole("heading", { name: "Check limiter test coverage" });
  const subRail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  expect(
    within(subRail).queryByRole("button", { name: /Open src\/storage\.rs/i }),
  ).toBeNull();
  const subInspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  await user.click(
    within(subInspector).getByRole("tab", { name: "storage.rs" }),
  );
  await within(subInspector).findByRole("region", {
    name: "Unified diff for src/storage.rs",
  });
  expect(
    within(subInspector).queryByRole("button", { name: /Add review comment/i }),
  ).toBeNull();
});

test("committing via ChatGitInspectorBar refreshes open DiffStage and file-line fingerprint updates git status without item count change", async () => {
  const user = userEvent.setup();
  const baseChat = inspectorChat();
  const { client } = setup({
    ...baseChat,
    chat: {
      ...baseChat.chat,
      folder: {
        ...baseChat.chat.folder,
        path: "/repo/ticketd",
        missing: false,
        managed: false,
        branch: { kind: "branch", name: "chat-7277" },
      },
    },
  });
  client.setGitStatus("chat-insp", {
    is_git_repo: true,
    branch: "chat-7277",
    detached: false,
    ahead: 1,
    behind: 0,
    dirty_count: 2,
    staged_count: 1,
    dirty_added: 12,
    dirty_removed: 4,
    pr_url: null,
  });
  const gitStatusSpy = vi.spyOn(client, "gitStatus");
  const fileDiffSpy = vi.spyOn(client, "fileDiff");

  await openChat("Inspector conversation", 1600);
  await openStepDiff(user, "storage.rs");
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });

  await within(inspector).findByRole("region", {
    name: "Unified diff for src/storage.rs",
  });
  const initialDiffCalls = fileDiffSpy.mock.calls.length;
  const initialGitCalls = gitStatusSpy.mock.calls.length;
  expect(initialGitCalls).toBeGreaterThanOrEqual(1);

  // Committing via the bar immediately triggers a fresh fileDiff read in DiffStage.
  const gitBar = inspector.querySelector(".git-inspect-bar") as HTMLElement;
  await user.click(within(gitBar).getByRole("button", { name: "Commit…" }));
  const input =
    await within(inspector).findByLabelText<HTMLTextAreaElement>(
      "Commit message",
    );
  input.focus();
  await user.keyboard("feat: refresh diff on commit");
  await user.click(within(inspector).getByRole("button", { name: "Commit" }));

  await waitFor(() => {
    expect(fileDiffSpy.mock.calls.length).toBeGreaterThan(initialDiffCalls);
  });

  // Updating files stats (without changing items.length) triggers ChatGitInspectorBar refresh.
  const callsAfterCommit = gitStatusSpy.mock.calls.length;
  client.setGitStatus("chat-insp", {
    is_git_repo: true,
    branch: "chat-7277",
    detached: false,
    ahead: 2,
    behind: 0,
    dirty_count: 1,
    staged_count: 0,
    dirty_added: 3,
    dirty_removed: 1,
    pr_url: null,
  });
  const updatedFilesItem = (baseChat.items ?? []).find(
    (item): item is Extract<TranscriptItem, { kind: "files" }> =>
      item.kind === "files",
  )!;
  await act(async () => {
    client.push("chat-insp", {
      ...updatedFilesItem,
      files: updatedFilesItem.files.map((file, idx) =>
        idx === 0 ? { ...file, added_lines: 99 } : file,
      ),
    });
  });

  await waitFor(() => {
    expect(gitStatusSpy.mock.calls.length).toBeGreaterThan(callsAfterCommit);
  });
});

test("closing the compact linked-ticket inspector returns focus to the header ticket", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation", 480);

  const chat = screen.getByRole("region", { name: "Inspector conversation" });
  const chip = within(chat).getByRole("button", {
    name: "Open T-KQ29 Rate limit API",
    pressed: false,
  });
  chip.focus();
  await user.keyboard("{Enter}");

  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  await within(inspector).findByRole("heading", { name: "T-KQ29" });
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  await waitFor(() => expect(document.activeElement).toBe(chip));
});

test("useBackLayer steps back while linked ticket is open in Tabs and Escape closes Find before dismissing ticket", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation", 1600);

  // Open linked ticket T-KQ29 inside Tabs and verify Find closes before dismissing the ticket on Escape.
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(within(rail).getByRole("button", { name: /Open T-KQ29/ }));
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  const ticketHeading = await within(inspector).findByRole("heading", {
    name: "T-KQ29",
  });

  // Expand Tabs while besideTicket is active -> closeBackLayer() restores expand instead of bypassing Tabs.
  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );
  const layout = document.querySelector(".chat-layout")!;
  expect(layout.hasAttribute("data-inspector-maximized")).toBe(true);
  act(() => {
    expect(closeBackLayer()).toBe(true);
  });
  expect(layout.hasAttribute("data-inspector-maximized")).toBe(false);
  expect(screen.getByRole("complementary", { name: "Tabs" })).toBeTruthy();

  // Open Find in Chat via Chat actions -> Escape closes Find BEFORE closing the beside ticket.
  await user.click(screen.getByRole("button", { name: "Chat actions" }));
  await user.click(
    await screen.findByRole("menuitem", { name: /Find in Chat/i }),
  );
  expect(screen.getByRole("searchbox", { name: "Find in Chat" })).toBeTruthy();
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(screen.queryByRole("searchbox", { name: "Find in Chat" })).toBeNull();
  expect(screen.getByRole("complementary", { name: "Tabs" })).toBeTruthy();

  // Next Escape inside Tabs dismisses the beside ticket while inline Chat details stays mounted.
  ticketHeading.focus();
  fireEvent.keyDown(ticketHeading, { key: "Escape" });
  await waitFor(() =>
    expect(screen.queryByRole("heading", { name: "T-KQ29" })).toBeNull(),
  );
  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  expect(
    await screen.findByRole("complementary", { name: "Chat details" }),
  ).toBeTruthy();
});

test("narrow Tabs panel Add to chat restores the main composer and keeps the diff tab available", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  const { workspace, layout } = await openChat("Inspector conversation", 1600);

  await openStepDiff(user, "storage.rs");
  await screen.findByRole("complementary", { name: "Tabs" });

  resize(workspace, 784);
  if (layout) resize(layout, 736);
  const narrowPanel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  await user.click(
    await within(narrowPanel).findByRole("button", {
      name: "Add review comment on line 1",
    }),
  );
  const draftInput = within(narrowPanel).getByLabelText(
    "Review comment for line 1",
  );
  draftInput.focus();
  await user.keyboard("Extract helper");
  await user.click(
    within(narrowPanel).getByRole("button", { name: "Add to chat" }),
  );

  expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();
  const mainComposer = screen.getByRole("textbox") as HTMLTextAreaElement;
  await waitFor(() => expect(document.activeElement).toBe(mainComposer));
  expect(screen.getByText("Extract helper")).toBeTruthy();
  expect(mainComposer.value).toBe("");
  expect(mainComposer.selectionStart).toBe(mainComposer.value.length);
  expect(mainComposer.closest("[inert]")).toBeNull();
  await user.click(screen.getByRole("button", { name: "Tabs" }));
  const restoredPanel = screen.getByRole("complementary", { name: "Tabs" });
  expect(
    within(restoredPanel).getByRole("tab", {
      name: "storage.rs",
      selected: true,
    }),
  ).toBeTruthy();
});

test("unfocused Escape on document.body or outer shell landmark cascades from maximized inspector to docked inspector to Chat details without stealing outside inputs", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  const { layout } = await openChat("Inspector conversation", 1600);
  expect(layout).toBeTruthy();

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  await user.click(
    within(inspector).getByRole("button", { name: "Expand Tabs" }),
  );
  expect(layout!.hasAttribute("data-inspector-maximized")).toBe(true);

  const outsideInput = document.createElement("input");
  document.body.appendChild(outsideInput);
  try {
    outsideInput.focus();
    fireEvent.keyDown(outsideInput, { key: "Escape" });
    expect(layout!.hasAttribute("data-inspector-maximized")).toBe(true);
  } finally {
    outsideInput.remove();
  }

  // Simulate outer shell container (<main class="content-panel" tabIndex={-1}>) holding focus in WebKit.
  const outerShell = layout!.parentElement!;
  fireEvent.keyDown(outerShell, { key: "Escape" });
  expect(layout!.hasAttribute("data-inspector-maximized")).toBe(false);
  expect(
    await screen.findByRole("complementary", { name: "Tabs" }),
  ).toBeTruthy();
  expect(
    await screen.findByRole("complementary", { name: "Chat details" }),
  ).toBeTruthy();
});

// One effective Turn state: Enter and the primary button choose the same action
// in the inline and the maximized composer.
for (const stage of ["idle", "starting", "running"] as const) {
  for (const layout of ["inline", "maximized"] as const) {
    for (const submit of ["enter", "click"] as const) {
      test(`${submit} in the ${layout} composer while ${stage} ${stage === "idle" ? "sends" : "queues"} once`, async () => {
        const user = userEvent.setup();
        const demo = inspectorChat();
        demo.chat = {
          ...demo.chat,
          activity: stage === "running" ? "working" : "idle",
          turn_running: stage === "running",
          steering: { available: true, images_refused: false },
          queue: [],
          problem: null,
          // The "starting" stage mirrors the snapshot asserted by the Rust test
          // `follow_up_sent_while_a_setting_is_pending_queues_once_when_the_turn_starts`:
          // idle, no problem, a composer, and the last message still sending.
          has_composer: true,
        };
        if (stage === "starting")
          demo.items = [
            ...(demo.items ?? []),
            {
              id: "user-saved",
              at: "2026-12-09T12:00:00Z",
              kind: "user",
              text: "Start now",
              delivery: "sending",
            },
          ];
        const { client } = setup(demo);
        const queue = vi.spyOn(client, "queue").mockResolvedValue(undefined);
        const send = vi.spyOn(client, "send").mockResolvedValue(undefined);
        await openChat("Inspector conversation");
        const rail = await screen.findByRole("complementary", {
          name: "Chat details",
        });
        await user.click(
          within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
        );
        const inspector = await screen.findByRole("complementary", {
          name: "Tabs",
        });
        fireEvent.change(screen.getByRole("textbox"), {
          target: { value: "Follow-up" },
        });
        if (layout === "maximized")
          await user.click(
            within(inspector).getByRole("button", {
              name: "Expand Tabs",
            }),
          );
        const target = layout === "inline" ? screen : within(inspector);
        const box = target.getByRole("textbox");
        expect(box).toHaveProperty("value", "Follow-up");
        const label = stage === "idle" ? "Send" : "Queue";
        if (submit === "enter") fireEvent.keyDown(box, { key: "Enter" });
        else await user.click(target.getByRole("button", { name: label }));
        await waitFor(() =>
          expect(queue.mock.calls.length + send.mock.calls.length).toBe(1),
        );
        expect({
          queue: queue.mock.calls.length,
          send: send.mock.calls.length,
        }).toEqual(
          stage === "idle" ? { queue: 0, send: 1 } : { queue: 1, send: 0 },
        );
        expect((queue.mock.calls[0] ?? send.mock.calls[0])?.[1]).toBe(
          "Follow-up",
        );
      }, 60000);
    }
  }
}

// The Main Chat composer in either layout, over a Chat in the given state.
async function openComposer(
  layout: "inline" | "maximized",
  change: (demo: ReturnType<typeof inspectorChat>) => void,
) {
  const user = userEvent.setup();
  const demo = inspectorChat();
  demo.chat = {
    ...demo.chat,
    activity: "idle",
    turn_running: false,
    steering: { available: true, images_refused: false },
    queue: [],
    problem: null,
    has_composer: true,
  };
  change(demo);
  const { client } = setup(demo);
  const queue = vi.spyOn(client, "queue").mockResolvedValue(undefined);
  const send = vi.spyOn(client, "send").mockResolvedValue(undefined);
  await openChat("Inspector conversation");
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  fireEvent.change(screen.getByRole("textbox"), {
    target: { value: "Follow-up" },
  });
  if (layout === "maximized")
    await user.click(
      within(inspector).getByRole("button", { name: "Expand Tabs" }),
    );
  const target = layout === "inline" ? screen : within(inspector);
  return { user, queue, send, target, box: target.getByRole("textbox") };
}

const sendingMessage = (owner?: string) =>
  ({
    id: owner ? "user-owned" : "user-saved",
    at: "2026-12-09T12:00:00Z",
    kind: "user",
    text: "Start now",
    delivery: "sending",
    ...(owner && { owner }),
  }) as const;

for (const layout of ["inline", "maximized"] as const) {
  describe(`${layout} composer`, () => {
    test("a message still sending for a sub-agent does not make the Main Chat's turn start", async () => {
      const { box, queue, send } = await openComposer(layout, (demo) => {
        demo.items = [...(demo.items ?? []), sendingMessage("sub-agent-1")];
      });
      fireEvent.keyDown(box, { key: "Enter" });
      await waitFor(() => expect(send).toHaveBeenCalledTimes(1));
      expect(queue).not.toHaveBeenCalled();
    });

    test("Cmd+Enter steers the running turn when the harness can", async () => {
      const { box, queue, send } = await openComposer(layout, (demo) => {
        demo.chat = { ...demo.chat, activity: "working", turn_running: true };
      });
      fireEvent.keyDown(box, { key: "Enter", metaKey: true });
      await waitFor(() => expect(send).toHaveBeenCalledTimes(1));
      // `send` while a turn runs is the Steer; Queue is the other call.
      expect(send).toHaveBeenCalledWith(expect.any(String), "Follow-up", []);
      expect(queue).not.toHaveBeenCalled();
    });

    for (const key of ["Enter", "Cmd+Enter"] as const) {
      const press = (box: HTMLElement) =>
        fireEvent.keyDown(box, {
          key: "Enter",
          ...(key === "Cmd+Enter" && { metaKey: true }),
        });

      test(`${key} with a harness that cannot steer only queues`, async () => {
        const { box, queue, send } = await openComposer(layout, (demo) => {
          demo.chat = {
            ...demo.chat,
            activity: "working",
            turn_running: true,
            steering: { available: false, images_refused: false },
          };
        });
        press(box);
        await waitFor(() => expect(queue).toHaveBeenCalledTimes(1));
        expect(queue).toHaveBeenCalledWith(expect.any(String), "Follow-up", []);
        expect(send).not.toHaveBeenCalled();
      });

      test(`${key} with an image the running turn cannot take queues it and does not steer`, async () => {
        const { box, queue, send, target } = await openComposer(
          layout,
          (demo) => {
            demo.chat = {
              ...demo.chat,
              activity: "working",
              turn_running: true,
              steering: { available: true, images_refused: true },
            };
          },
        );
        const png =
          "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jhQAAAABJRU5ErkJggg==";
        const image = new File(
          [Uint8Array.from(atob(png), (byte) => byte.charCodeAt(0))],
          "shot.png",
          { type: "image/png" },
        );
        fireEvent.paste(box, {
          clipboardData: {
            files: [image],
            items: [
              { kind: "file", type: "image/png", getAsFile: () => image },
            ],
          },
        });
        await target.findByRole("img", { name: "shot.png" });
        press(box);
        await waitFor(() => expect(queue).toHaveBeenCalledTimes(1));
        expect(queue.mock.calls[0]?.[1]).toBe("Follow-up");
        expect(queue.mock.calls[0]?.[3]).toEqual([
          expect.objectContaining({ name: "shot.png" }),
        ]);
        expect(send).not.toHaveBeenCalled();
      });
    }

    test("a draft with a file sent while the turn is starting queues once with the file", async () => {
      const { box, queue, send, target } = await openComposer(
        layout,
        (demo) => {
          demo.items = [...(demo.items ?? []), sendingMessage()];
        },
      );
      const file = new File(["notes"], "notes.txt", { type: "text/plain" });
      fireEvent.paste(box, { clipboardData: { files: [file] } });
      await target.findByRole("button", { name: "Remove notes.txt" });
      // The file is read before the message can go: wait for the button to enable.
      const button = target.getByRole<HTMLButtonElement>("button", {
        name: "Queue",
      });
      await waitFor(() => expect(button.disabled).toBe(false));
      fireEvent.keyDown(box, { key: "Enter" });
      await waitFor(() => expect(queue).toHaveBeenCalledTimes(1));
      expect(send).not.toHaveBeenCalled();
      expect(queue.mock.calls[0]?.[3]).toEqual([
        expect.objectContaining({ name: "notes.txt" }),
      ]);
    });
  });
}
