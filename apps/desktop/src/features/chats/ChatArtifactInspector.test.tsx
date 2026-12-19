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
  ChatClientContext,
  type TranscriptItem,
} from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { ChatArtifactInspector } from "@/features/chats/ChatArtifactInspector";
import {
  createChatFileTabs,
  type ChatFileTarget,
} from "@/features/chats/chat-file-tabs";
import { clearReviewComments } from "@/features/chats/diff-review-drafts";
import { claudeTasks } from "@/features/chats/background-task-fixtures";
import {
  chatState,
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";
import { clearQuoteDrafts } from "@/features/chats/quotes";
import { useChatFeature } from "@/features/chats/use-chats";
import { closeBackLayer } from "@/lib/back-layers";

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

function setup(chat: MockChat, options?: { defaultBeside?: string | null }) {
  const client = createMockChatClient({ chats: [chat] });
  vi.spyOn(client, "fileDiff").mockImplementation(async (_chatId, path) => ({
    path,
    binary: false,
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
  }));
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
  return { workspace, layout };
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
  clearReviewComments("chat-insp");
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

test.each([1500, 480])(
  "Quick Look returns to the same file reader before Escape returns to the draft and opener at %ipx",
  async (width) => {
    const user = userEvent.setup();
    setup(inspectorChat());
    await openChat("Inspector conversation", width);
    const chat = screen.getByRole("region", { name: "Inspector conversation" });
    const composer = within(chat).getByRole("textbox") as HTMLTextAreaElement;
    composer.focus();
    await user.keyboard("Keep my reply");
    expect(composer.value).toBe("Keep my reply");
    const opener = within(chat).getByRole("button", { name: /notes\.txt/ });
    const transcript = opener.closest<HTMLElement>(".chat-scroll")!;
    transcript.scrollTop = 75;
    await user.click(opener);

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
    if (width === 1500) await user.keyboard("{Escape}");
    else fireEvent(quickLook, new Event("cancel", { cancelable: true }));
    expect(find.isConnected).toBe(false);
    expect(screen.getByRole("dialog", { name: "Quick Look: notes.txt" })).toBe(
      quickLook,
    );
    reader.scrollTop = 294;
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: /Quick Look/ })).toBeNull();
    expect(screen.getByRole("region", { name: "notes.txt" })).toBe(reader);
    expect(screen.getByRole("group", { name: "Preview files" })).toBeTruthy();
    expect(reader.scrollTop).toBe(126);
    expect(document.activeElement).toBe(expand);

    transcript.scrollTop = 130;
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("region", { name: "notes.txt" })).toBeNull();
    await waitFor(() => expect(document.activeElement).toBe(opener));
    expect(transcript.scrollTop).toBe(75);
    expect(screen.getByRole<HTMLTextAreaElement>("textbox").value).toBe(
      "Keep my reply",
    );
  },
);

test.each([
  [1500, 480],
  [480, 1500],
])(
  "Quick Look returns the same scriptless frame when the width changes from %ipx to %ipx",
  async (from, to) => {
    const user = userEvent.setup();
    const { client } = setup(inspectorChat());
    vi.mocked(client.attachmentPreview).mockResolvedValue({
      kind: "html",
      text: "<h1>Release report</h1><p>Checks passed.</p>",
    });
    const { workspace, layout } = await openChat(
      "Inspector conversation",
      from,
    );
    const chat = within(
      screen.getByRole("region", { name: "Inspector conversation" }),
    );
    await user.click(chat.getByRole("button", { name: "notes.txt" }));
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

    resize(workspace, to);
    if (layout) resize(layout, to - 260);
    expect(screen.getByRole("dialog", { name: "Quick Look: notes.txt" })).toBe(
      dialog,
    );
    expect(popupFrame.isConnected).toBe(true);
    expect(
      screen.queryByRole("dialog", { name: "Artifact inspector" }),
    ).toBeNull();
    await user.keyboard("{Escape}");

    const inspector = screen.getByRole(to < 840 ? "dialog" : "complementary", {
      name: "Artifact inspector",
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

test("closing after a direct file switch returns to the new transcript position and opener", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation");
  const chat = within(
    screen.getByRole("region", { name: "Inspector conversation" }),
  );
  const first = chat.getByRole("button", { name: "notes.txt" });
  const second = chat.getByRole("button", { name: "appendix.txt" });
  const transcript = first.closest<HTMLElement>(".chat-scroll")!;
  transcript.scrollTop = 30;
  await user.click(first);
  transcript.scrollTop = 530;
  await user.click(second);
  transcript.scrollTop = 850;
  await user.click(
    screen.getByRole("button", { name: "Close Artifact inspector" }),
  );
  expect(document.activeElement).toBe(second);
  expect(transcript.scrollTop).toBe(530);
});

test("closing the file drawer with its button returns focus to the transcript file", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation", 480);
  const opener = screen.getByRole("button", { name: "notes.txt" });
  await user.click(opener);
  const drawer = await screen.findByRole("dialog", {
    name: "Artifact inspector",
  });
  await user.click(
    within(drawer).getByRole("button", { name: "Close Artifact inspector" }),
  );
  await waitFor(() => expect(document.activeElement).toBe(opener));
});

test("file stepping stays within the message and follows its order", async () => {
  const user = userEvent.setup();
  const chat = inspectorChat();
  const client = createMockChatClient({ chats: [chat] });
  vi.spyOn(client, "attachmentPreview").mockResolvedValue({
    kind: "text",
    text: "File contents",
  });
  const store = createChatFileTabs().forChat(chat.chat.id);
  const report: ChatFileTarget = {
    kind: "sent",
    title: "report.txt",
    file: { id: "report", name: "report.txt", media_type: "text/plain" },
  };
  const notes: ChatFileTarget = {
    kind: "sent",
    title: "notes.txt",
    file: { id: "notes", name: "notes.txt", media_type: "text/plain" },
  };
  store.open(report, [report, notes]);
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
  await openChat("Inspector conversation");
  fireEvent.click(await screen.findByRole("button", { name: "Open First" }));

  const navigation = await screen.findByRole("group", {
    name: "Files in this message",
  });
  const previous = within(navigation).getByRole<HTMLButtonElement>("button", {
    name: "Previous file",
  });
  const next = within(navigation).getByRole<HTMLButtonElement>("button", {
    name: "Next file",
  });
  expect(previous.disabled).toBe(true);
  expect(within(navigation).getByText("1 of 2")).toBeTruthy();
  fireEvent.click(next);
  expect(within(navigation).getByText("2 of 2")).toBeTruthy();
  expect(next.disabled).toBe(true);
  fireEvent.click(previous);
  expect(within(navigation).getByText("1 of 2")).toBeTruthy();
});

test("unified 440px Artifact inspector keeps center stream live, switches mode tabs and multi-file pills, and returns cleanly to Chat details", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation");

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  expect(within(rail).queryByRole("tab", { name: "Changes" })).toBeNull();

  // Switch Activity filter before inspecting to verify rail state survives roundtrip.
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
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  expect(inspector.getAttribute("data-mode")).toBe("inspector");
  expect(
    screen.queryByRole("complementary", { name: "Chat details" }),
  ).toBeNull();

  // Center chat stream and composer remain visible side-by-side.
  expect(
    screen.getByRole("region", { name: "Inspector conversation" }),
  ).toBeTruthy();
  expect(screen.getByRole("textbox")).toBeTruthy();

  // Mode underline tabs + multi-file switcher pills + .inspect-stage/.inspect-footer hooks.
  const tablist = within(inspector).getByRole("tablist", {
    name: "Artifact inspector",
  });
  expect(tablist.className).toContain("inspect-tabs");
  expect(
    within(tablist).getByRole("tab", { name: "Changes", selected: true }),
  ).toBeTruthy();
  expect(inspector.querySelector(".inspect-stage")).toBeTruthy();
  expect(inspector.querySelector(".inspect-footer")).toBeNull();

  const switcher = within(inspector).getByRole("group", {
    name: "Changed files",
  });
  await user.click(
    within(switcher).getByRole("button", { name: /workspace\.rs/ }),
  );
  expect(
    within(inspector).getByRole("region", { name: "src/workspace.rs" }),
  ).toBeTruthy();

  // Back to Chat details preserves SubAgentTree Live filter state.
  await user.click(
    within(inspector).getByRole("button", { name: "Back to Chat details" }),
  );
  const restoredRail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  expect(
    within(restoredRail)
      .getByRole("radio", { name: "Live" })
      .getAttribute("aria-checked"),
  ).toBe("true");
});

test("Task log, Preview, and embedded Ticket share the 440px inspector without nested chat-beside seam", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation");

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(within(rail).getByRole("button", { name: /Lint the API/ }));
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  expect(
    within(inspector).getByRole("tab", { name: "Task log", selected: true }),
  ).toBeTruthy();
  expect(await within(inspector).findByText(/line 1: ok/)).toBeTruthy();

  // Also open linked ticket and verify Ticket mode tab renders ChatTicketPane embedded.
  await user.click(
    within(inspector).getByRole("button", { name: "Back to Chat details" }),
  );
  const restored = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(restored).getByRole("button", { name: /Open T-KQ29/ }),
  );
  const ticketInspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  expect(
    within(ticketInspector).getByRole("tab", {
      name: "T-KQ29",
      selected: true,
    }),
  ).toBeTruthy();
  expect(
    ticketInspector.querySelector(".chat-beside-ticket[data-embedded]"),
  ).toBeTruthy();
  await waitFor(() =>
    expect(
      within(ticketInspector).getByRole("heading", { name: "T-KQ29" }),
    ).toBeTruthy(),
  );
});

test.each(["Back to Chat details", "Escape"])(
  "%s returns focus to the task that opened a docked Task log",
  async (exit) => {
    const user = userEvent.setup();
    setup(inspectorChat());
    // At this width details are a rail, while the inspector opens in a drawer.
    await openChat("Inspector conversation", 1040);
    const rail = await screen.findByRole("complementary", {
      name: "Chat details",
    });
    await user.click(within(rail).getByRole("radio", { name: "Tasks" }));
    const task = within(rail).getByRole("button", { name: /Build the docs/ });
    task.focus();
    await user.keyboard("{Enter}");
    const inspector = await screen.findByRole("dialog", {
      name: "Artifact inspector",
    });
    const back = within(inspector).getByRole("button", {
      name: "Back to Chat details",
    });
    back.focus();
    await user.keyboard(exit === "Escape" ? "{Escape}" : "{Enter}");

    const restored = await screen.findByRole("complementary", {
      name: "Chat details",
    });
    const rebuiltTask = within(restored).getByRole("button", {
      name: /Build the docs/,
    });
    expect(rebuiltTask).not.toBe(task);
    expect(
      await within(restored).findByRole("radio", { name: "Tasks" }),
    ).toHaveProperty("ariaChecked", "true");
    await waitFor(() => expect(document.activeElement).toBe(rebuiltTask));
  },
);

test("Maximize hides center stream with inert, shares live draft in floating composer pill, and Escape restores", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation");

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
    name: "Artifact inspector",
  });
  const centerPane = screen.getByRole("region", {
    name: "Inspector conversation",
  });
  await user.click(
    within(inspector).getByRole("button", { name: "Maximize inspector" }),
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
    await openChat("Inspector conversation");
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
      await screen.findByRole("complementary", { name: "Artifact inspector" }),
    );
    await user.click(
      inspector.getByRole("button", { name: "Maximize inspector" }),
    );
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
  await openChat("Inspector conversation");

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  await user.click(
    within(inspector).getByRole("button", { name: "Maximize inspector" }),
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

test("workspace breakpoints keep list open at 1200, auto-collapse with inline rail at 1040, and use the drawer at 784 and 480", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  const { workspace, layout } = await openChat("Inspector conversation", 1200);

  // At 1200px workspace (1440px window), list and inline rail stay open.
  expect(
    screen.getByRole("button", { name: "Collapse Chat list" }),
  ).toBeTruthy();
  const composer = screen.getByRole("textbox") as HTMLTextAreaElement;
  composer.focus();
  await user.keyboard("Keep across resizes");
  expect(composer.value).toBe("Keep across resizes");

  await user.click(
    within(
      screen.getByRole("region", { name: "Inspector conversation" }),
    ).getByRole("button", { name: "notes.txt" }),
  );
  await screen.findByRole("complementary", { name: "Artifact inspector" });
  expect(
    screen.getByRole("button", { name: "Collapse Chat list" }),
  ).toBeTruthy();

  // At 1040px workspace (1280px window), list auto-collapses while inline inspector remains docked.
  resize(workspace, 1040);
  if (layout) resize(layout, 992);
  expect(
    await screen.findByRole("button", { name: "Expand Chat list" }),
  ).toBeTruthy();
  expect(
    await screen.findByRole("complementary", { name: "Artifact inspector" }),
  ).toBeTruthy();

  // At 784px workspace (1024px window), inspector switches to the drawer.
  resize(workspace, 784);
  if (layout) resize(layout, 736);
  const tabletDrawer = await screen.findByRole("dialog", {
    name: "Artifact inspector",
  });
  expect(
    within(tabletDrawer).queryByRole("button", { name: /Maximize inspector/i }),
  ).toBeNull();

  // At 480px workspace, narrow drawer stays open and preserves draft.
  resize(workspace, 480);
  if (layout) resize(layout, 480);
  const narrowDrawer = await screen.findByRole("dialog", {
    name: "Artifact inspector",
  });
  expect(narrowDrawer).toBeTruthy();
  expect(composer.value).toBe("Keep across resizes");

  // Resize back to 1200px and close inspector: list restores expanded!
  resize(workspace, 1200);
  if (layout) resize(layout, 940);
  const restoredInspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  await user.click(
    within(restoredInspector).getByRole("button", {
      name: "Close Artifact inspector",
    }),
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

  const showBtn = screen.queryByRole("button", { name: /^Show Chat details/ });
  if (showBtn) fireEvent.click(showBtn);
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/lib\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  await user.click(
    within(inspector).getByRole("button", { name: "Maximize inspector" }),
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
  await openChat("Inspector conversation");

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  await user.click(
    within(inspector).getByRole("button", { name: "Maximize inspector" }),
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

test("preserves the selected Preview mode and scroll offset across 1200 <-> 784 <-> 480 resizes", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  const { workspace, layout } = await openChat("Inspector conversation", 1200);

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  let inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });

  // Switch from Changes to the file reader and scroll.
  await user.click(
    within(
      screen.getByRole("region", { name: "Inspector conversation" }),
    ).getByRole("button", { name: "notes.txt" }),
  );
  await within(inspector).findByText("Side-by-side attachment preview");

  const scrollBox = inspector.querySelector(
    ".inspect-stage-scroll:not([hidden])",
  ) as HTMLElement;
  Object.defineProperty(scrollBox, "scrollTop", {
    configurable: true,
    writable: true,
    value: 140,
  });
  fireEvent.scroll(scrollBox);

  // Switch into the compact drawer (784px -> 480px) and verify mode and scroll survive.
  resize(workspace, 784);
  if (layout) resize(layout, 736);
  let drawer = await screen.findByRole("dialog", {
    name: "Artifact inspector",
  });
  expect(
    within(drawer).getByRole("tab", { name: "Preview", selected: true }),
  ).toBeTruthy();
  const drawerScroll = drawer.querySelector(
    ".inspect-stage-scroll:not([hidden])",
  ) as HTMLElement;
  expect(drawerScroll.scrollTop).toBe(140);

  resize(workspace, 480);
  if (layout) resize(layout, 480);
  drawer = await screen.findByRole("dialog", { name: "Artifact inspector" });
  expect(
    within(drawer).getByRole("tab", { name: "Preview", selected: true }),
  ).toBeTruthy();

  // Resize back to 1200px: the reader and scroll position return to the rail.
  resize(workspace, 1200);
  if (layout) resize(layout, 940);
  inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  expect(
    within(inspector).getByRole("tab", { name: "Preview", selected: true }),
  ).toBeTruthy();
  const restoredScroll = inspector.querySelector(
    ".inspect-stage-scroll:not([hidden])",
  ) as HTMLElement;
  expect(restoredScroll.scrollTop).toBe(140);
});

test("re-clicking an already-active artifact from transcript while viewing Ticket switches mode back to that artifact", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation");

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(within(rail).getByRole("button", { name: /Open T-KQ29/ }));
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  expect(
    within(inspector).getByRole("tab", { name: "T-KQ29", selected: true }),
  ).toBeTruthy();

  // Open notes.txt -> switches to Preview, then manually switch back to T-KQ29 Ticket tab.
  const conversation = screen.getByRole("region", {
    name: "Inspector conversation",
  });
  const notesBtn = within(conversation).getByRole("button", {
    name: "notes.txt",
  });
  await user.click(notesBtn);
  expect(
    within(inspector).getByRole("tab", { name: "Preview", selected: true }),
  ).toBeTruthy();

  const ticketTab = within(inspector).getByRole("tab", { name: "T-KQ29" });
  fireEvent.mouseDown(ticketTab, { button: 0 });
  fireEvent.click(ticketTab);
  expect(
    within(inspector).getByRole("tab", { name: "T-KQ29", selected: true }),
  ).toBeTruthy();

  // Re-click the already-active notes.txt artifact: selectedMode switches back to Preview!
  await user.click(notesBtn);
  expect(
    within(inspector).getByRole("tab", { name: "Preview", selected: true }),
  ).toBeTruthy();
  expect(
    await within(inspector).findByText("Side-by-side attachment preview"),
  ).toBeTruthy();

  // Manual Tabs.List arrow-key switching moves focus and activates on Enter.
  const previewTab = within(inspector).getByRole("tab", { name: "Preview" });
  previewTab.focus();
  await user.keyboard("{ArrowRight}");
  expect(document.activeElement).toBe(
    within(inspector).getByRole("tab", { name: "T-KQ29" }),
  );
  await user.keyboard("{Enter}");
  expect(
    within(inspector).getByRole("tab", { name: "T-KQ29", selected: true }),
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
  await openChat("Inspector conversation");

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  await user.click(
    within(inspector).getByRole("button", { name: "Maximize inspector" }),
  );

  // Dock sits outside tabpanel stage so pill never overlaps stage content.
  const dock = inspector.querySelector(".inspect-floating-dock") as HTMLElement;
  expect(dock).toBeTruthy();
  const changesStage = within(inspector).getByRole("tabpanel", {
    name: "Changes",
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
    within(inspector).getByRole("button", { name: "Restore inspector" }),
  );
  await user.click(
    within(inspector).getByRole("button", { name: "Back to Chat details" }),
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
  await user.click(
    within(railInSubAgent).getByRole("button", {
      name: /Open src\/storage\.rs/i,
    }),
  );
  const subInspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  await user.click(
    within(subInspector).getByRole("button", { name: "Maximize inspector" }),
  );
  expect(subInspector.querySelector(".floating-composer-pill")).toBeNull();
});

test("desktop Escape steps cleanly through maximize -> Chat details and exempts editable inputs inside embedded inspector", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation");

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  const fileRow = within(rail).getByRole("button", {
    name: /Open src\/storage\.rs/i,
  });
  await user.click(fileRow);
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });

  // Switch to embedded Ticket pane and type in editable filter input inside embedded ticket if present, or input element: Escape inside an editable input must NOT un-maximize or close.
  await user.click(
    within(inspector).getByRole("button", { name: "Maximize inspector" }),
  );
  const editable = document.createElement("input");
  within(inspector)
    .getByRole("tabpanel", { name: "Changes" })
    .appendChild(editable);
  editable.focus();
  fireEvent.keyDown(editable, { key: "Escape" });
  expect(
    document
      .querySelector(".chat-layout")
      ?.hasAttribute("data-inspector-maximized"),
  ).toBe(true);
  editable.remove();

  // Now press Escape from the stage: 1st Escape restores maximize, 2nd steps back to Chat details focusing fileRow.
  const stage = inspector.querySelector(
    ".inspect-stage-scroll:not([hidden])",
  ) as HTMLElement;
  stage.focus();
  fireEvent.keyDown(stage, { key: "Escape" });
  expect(
    document
      .querySelector(".chat-layout")
      ?.hasAttribute("data-inspector-maximized"),
  ).toBe(false);
  expect(
    screen.getByRole("complementary", { name: "Artifact inspector" }),
  ).toBeTruthy();

  fireEvent.keyDown(stage, { key: "Escape" });
  const restoredRail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  expect(restoredRail).toBeTruthy();
  await waitFor(() => expect(document.activeElement).toBe(fileRow));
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
    /\[data-chat-rail\] \.rail-sublist \.rail-row \{[^}]*padding-inline: 3px 8px;/,
  );
  expect(css).toMatch(
    /\.inspect-floating-dock \{\s*display: flex;\s*flex: none;\s*justify-content: center;/,
  );
});

test("Back to Chat details restores focus to the file that opened Preview", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation");
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  const file = within(rail).getByRole("button", { name: /notes\.txt/i });
  await user.click(file);
  await user.click(
    await screen.findByRole("button", { name: "Back to Chat details" }),
  );
  await waitFor(() => expect(document.activeElement).toBe(file));
});

test.each(["Preview", "Task log"])(
  "switching to Preview or Task log (%s) in the drawer keeps an unsaved Changes comment",
  async (mode) => {
    const user = userEvent.setup();
    setup(inspectorChat());
    const { workspace, layout } = await openChat(
      "Inspector conversation",
      1200,
    );
    const rail = await screen.findByRole("complementary", {
      name: "Chat details",
    });
    await user.click(
      within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
    );
    resize(workspace, 784);
    if (layout) resize(layout, 736);
    const drawer = await screen.findByRole("dialog", {
      name: "Artifact inspector",
    });
    await user.click(
      await within(drawer).findByRole("button", {
        name: "Add review comment on line 2",
      }),
    );
    const name = "Review comment for line 2";
    await user.type(
      within(drawer).getByRole("textbox", { name }),
      "Check this line",
    );
    await user.click(within(drawer).getByRole("tab", { name: mode }));
    await screen.findByRole("tab", { name: mode, selected: true });
    await user.click(screen.getByRole("tab", { name: "Changes" }));
    const input = await screen.findByRole<HTMLTextAreaElement>("textbox", {
      name,
    });
    expect(input.value).toBe("Check this line");
  },
);

test("batched diff review comments persist across file/mode switches and Send review appends to main composer without auto-sending", async () => {
  const user = userEvent.setup();
  const { client } = setup(inspectorChat());
  const sendSpy = vi.spyOn(client, "send");
  const queueSpy = vi.spyOn(client, "queue");
  await openChat("Inspector conversation");

  const composer = screen.getByRole("textbox") as HTMLTextAreaElement;
  composer.focus();
  await user.keyboard("Keep existing note");
  expect(composer.value).toBe("Keep existing note");

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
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
    name: "Add comment",
  }) as HTMLButtonElement;
  expect(addBtn.disabled).toBe(false);
  fireEvent.click(addBtn);
  expect(inspector.querySelector(".diff-comment-draft")).toBeNull();
  expect(inspector.querySelector(".diff-review-thread")).toBeTruthy();

  // Batch bar renders in .inspect-footer with singular count.
  const footer = inspector.querySelector(".inspect-footer") as HTMLElement;
  expect(footer).toBeTruthy();
  const batchBar = footer.querySelector(".review-batch-bar") as HTMLElement;
  expect(batchBar).toBeTruthy();
  expect(within(batchBar).getByText("1 review comment")).toBeTruthy();

  // Switch to src/workspace.rs via file switcher and add a second comment.
  const switcher = within(inspector).getByRole("group", {
    name: "Changed files",
  });
  await user.click(
    within(switcher).getByRole("button", { name: /workspace\.rs/ }),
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
    within(inspector).getByRole("button", { name: "Add comment" }),
  );
  expect(within(batchBar).getByText("2 review comments")).toBeTruthy();

  // Switch mode to Preview and back to Changes: both comments & footer survive.
  await user.click(within(inspector).getByRole("tab", { name: "Preview" }));
  expect(within(batchBar).getByText("2 review comments")).toBeTruthy();
  await user.click(within(inspector).getByRole("tab", { name: "Changes" }));
  await user.click(
    within(switcher).getByRole("button", { name: /storage\.rs/ }),
  );
  expect(
    await within(inspector).findByText("Check WAL pragma error handling."),
  ).toBeTruthy();

  // Send review populates main composer after blank-line separator, clears batch, focuses composer, and never auto-sends.
  await user.click(
    within(batchBar).getByRole("button", { name: "Send review" }),
  );
  expect(sendSpy).not.toHaveBeenCalled();
  expect(queueSpy).not.toHaveBeenCalled();
  expect(inspector.querySelector(".inspect-footer")).toBeNull();
  expect(document.activeElement).toBe(composer);
  expect(composer.value).toBe(
    [
      "Keep existing note",
      "",
      "Review comments:",
      "",
      "`src/storage.rs`",
      "- `src/storage.rs:2`: Check WAL pragma error handling.",
      "",
      "`src/workspace.rs`",
      "- `src/workspace.rs:1`: Document workspace invariant.",
    ].join("\n"),
  );
});

test("Clear empties batched comments, maximized Send review focuses floating pill, and Escape closes only the open draft across modes", async () => {
  const user = userEvent.setup();
  const { client } = setup(inspectorChat());
  const sendSpy = vi.spyOn(client, "send");
  const { workspace, layout } = await openChat("Inspector conversation", 1200);

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });

  // Open a draft in side-by-side mode and press Escape on Cancel button: stays in Changes inspector.
  const gutter1 = await within(inspector).findByRole("button", {
    name: "Add review comment on line 1",
  });
  await user.click(gutter1);
  const cancelBtn = within(inspector).getByRole("button", { name: "Cancel" });
  cancelBtn.focus();
  fireEvent.keyDown(cancelBtn, { key: "Escape" });
  expect(inspector.querySelector(".diff-comment-draft")).toBeNull();
  expect(document.activeElement).toBe(gutter1);
  expect(
    screen.getByRole("complementary", { name: "Artifact inspector" }),
  ).toBeTruthy();

  // Add a comment, then test Clear.
  await user.click(gutter1);
  within(inspector)
    .getByRole("textbox", { name: "Review comment for line 1" })
    .focus();
  await user.keyboard("Temporary note");
  fireEvent.click(
    within(inspector).getByRole("button", { name: "Add comment" }),
  );
  expect(within(inspector).getByText("1 review comment")).toBeTruthy();
  await user.click(within(inspector).getByRole("button", { name: "Clear" }));
  expect(inspector.querySelector(".inspect-footer")).toBeNull();
  expect(inspector.querySelector(".diff-review-thread")).toBeNull();

  // Maximize inspector, open a draft, press Escape -> keeps maximized; then add comment and Send review -> focuses floating pill.
  await user.click(
    within(inspector).getByRole("button", { name: "Maximize inspector" }),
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
    within(inspector).getByRole("button", { name: "Add comment" }),
  );

  // Verify dock sits cleanly before footer in maximized flow.
  const dock = inspector.querySelector(".inspect-floating-dock") as HTMLElement;
  const footer = inspector.querySelector(".inspect-footer") as HTMLElement;
  expect(dock).toBeTruthy();
  expect(footer).toBeTruthy();
  expect(
    dock.compareDocumentPosition(footer) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();

  await user.click(within(footer).getByRole("button", { name: "Send review" }));
  expect(sendSpy).not.toHaveBeenCalled();
  const pillBox = within(dock).getByRole("textbox") as HTMLTextAreaElement;
  expect(document.activeElement).toBe(pillBox);
  expect(pillBox.value).toContain("Maximized review note");

  // Restore maximize and switch to compact drawer (784px): Escape on open draft keeps drawer open!
  await user.click(
    within(inspector).getByRole("button", { name: "Restore inspector" }),
  );
  resize(workspace, 784);
  if (layout) resize(layout, 736);
  const drawer = await screen.findByRole("dialog", {
    name: "Artifact inspector",
  });
  const drawerGutter = await within(drawer).findByRole("button", {
    name: "Add review comment on line 1",
  });
  await user.click(drawerGutter);
  const drawerInput = within(drawer).getByRole("textbox", {
    name: "Review comment for line 1",
  });
  fireEvent.keyDown(drawerInput, { key: "Escape" });
  expect(
    screen.getByRole("dialog", { name: "Artifact inspector" }),
  ).toBeTruthy();
  expect(drawer.querySelector(".diff-comment-draft")).toBeNull();
  expect(document.activeElement).toBe(drawerGutter);
});

test("diff-review CSS and surface-role CSS enforce visual-only separation, 44px coarse hit targets, outline focus, and >= 12px dock clearance", () => {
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

  // Layout CSS enforces outline-offset: 2px, >= 12px dock clearance, scroll clearance, and 44px coarse targets.
  expect(diffCss).toMatch(
    /\.diff-line-add:focus-visible\s*\{[^}]*outline:\s*2px solid var\(--ring\);[^}]*outline-offset:\s*2px;/,
  );
  expect(diffCss).toMatch(
    /\.chat-inspector:has\(\.review-batch-bar\)\s*\.inspect-floating-dock\s*\{[^}]*padding-bottom:\s*12px;/,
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

  await openChat("Inspector conversation");
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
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
  const fileSwitcher = within(inspector).getByRole("group", {
    name: "Changed files",
  });
  expect(
    fileSwitcher.compareDocumentPosition(input) &
      Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(
    within(fileSwitcher)
      .getByRole("button", { name: "storage.rs" })
      .getAttribute("aria-current"),
  ).toBe("true");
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
  expect(
    screen.getByRole("complementary", { name: "Artifact inspector" }),
  ).toBeTruthy();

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
  const sendSpy = vi.spyOn(client, "send");
  await openChat("Inspector conversation");

  const mainPane = document.querySelector(
    ".ticket-detail.chat-pane",
  ) as HTMLElement;
  const mainBox = within(mainPane).getByRole("textbox") as HTMLTextAreaElement;

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });

  await user.click(
    within(inspector).getByRole("button", { name: "Maximize inspector" }),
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
  await user.click(
    within(inspector).getByRole("button", { name: "Quote in composer" }),
  );
  expect(document.activeElement).toBe(pillBox);
  await user.keyboard("Look at line 2");
  await user.click(within(pill).getByRole("button", { name: "Send" }));

  await waitFor(() => {
    expect(sendSpy).toHaveBeenCalledTimes(1);
  });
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

  const { workspace, layout } = await openChat("Inspector conversation", 1200);
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });

  // Maximized mode: open commit drawer first, type draft, then open diff draft, then press Escape on FloatingComposerPill.
  await user.click(
    within(inspector).getByRole("button", { name: "Maximize inspector" }),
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
  const drawer = await screen.findByRole("dialog", {
    name: "Artifact inspector",
  });
  // Resizing keeps the Changes reader and its open commit drawer mounted.
  const drawerCommitToggle = within(drawer).getByRole("button", {
    name: "Commit…",
  });
  expect(
    within(drawer).getByLabelText<HTMLTextAreaElement>("Commit message").value,
  ).toBe("wip: preserve commit text");
  const drawerGutter1 = await within(drawer).findByRole("button", {
    name: "Add review comment on line 1",
  });
  await user.click(drawerGutter1);
  expect(drawer.querySelector(".diff-comment-draft")).toBeTruthy();
  expect(drawer.querySelector(".git-commit-drawer")).toBeTruthy();

  const closeDrawerBtn = within(drawer).getByRole("button", {
    name: "Close Artifact inspector",
  });
  closeDrawerBtn.focus();

  // 1st Escape from header button in Sheet dismisses diff draft first and restores focus to gutter +.
  fireEvent.keyDown(closeDrawerBtn, { key: "Escape" });
  expect(drawer.querySelector(".diff-comment-draft")).toBeNull();
  expect(document.activeElement).toBe(drawerGutter1);
  expect(drawer.querySelector(".git-commit-drawer")).toBeTruthy();
  expect(
    screen.getByRole("dialog", { name: "Artifact inspector" }),
  ).toBeTruthy();

  // 2nd Escape from header button in Sheet closes commit drawer next and restores focus to Commit….
  closeDrawerBtn.focus();
  fireEvent.keyDown(closeDrawerBtn, { key: "Escape" });
  expect(drawer.querySelector(".git-commit-drawer")).toBeNull();
  expect(document.activeElement).toBe(drawerCommitToggle);
  expect(
    screen.getByRole("dialog", { name: "Artifact inspector" }),
  ).toBeTruthy();

  // Restore desktop width, back to details, open sub-agent view, and verify diff review is disabled (!view).
  resize(workspace, 1200);
  if (layout) resize(layout, 940);
  const desktopInspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  await user.click(
    within(desktopInspector).getByRole("button", {
      name: "Back to Chat details",
    }),
  );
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
  await user.click(
    within(subRail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const subInspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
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

  await openChat("Inspector conversation");
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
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

test("closing the compact linked-ticket inspector returns focus to Chat context", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation", 480);

  const strip = screen.getByRole("group", { name: "Linked records" });
  const context = within(strip).getByRole("button", { name: /^Chat context/ });
  context.focus();
  await user.keyboard("{Enter}");

  const popover = await screen.findByRole("dialog", { name: "Chat context" });
  const chip = within(popover).getByRole("button", { name: /Open T-KQ29/ });
  chip.focus();
  await user.keyboard("{Enter}");

  const inspector = await screen.findByRole("dialog", {
    name: "Artifact inspector",
  });
  await within(inspector).findByRole("heading", { name: "T-KQ29" });
  await user.keyboard("{Escape}");
  await act(async () => {
    await new Promise<void>((resolve) => {
      requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
    });
  });
  expect(document.activeElement).toBe(context);
});

test("useBackLayer steps back while linked ticket is open in inspector and Escape closes Find before inspector", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  await openChat("Inspector conversation");

  // Open linked ticket T-KQ29 inside inspector and verify Find closes before inspector on Escape.
  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(within(rail).getByRole("button", { name: /Open T-KQ29/ }));
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  await within(inspector).findByRole("heading", { name: "T-KQ29" });

  // Maximize inspector while besideTicket is active -> closeBackLayer() restores maximize instead of bypassing inspector.
  await user.click(
    within(inspector).getByRole("button", { name: "Maximize inspector" }),
  );
  const layout = document.querySelector(".chat-layout")!;
  expect(layout.hasAttribute("data-inspector-maximized")).toBe(true);
  act(() => {
    expect(closeBackLayer()).toBe(true);
  });
  expect(layout.hasAttribute("data-inspector-maximized")).toBe(false);
  expect(
    screen.getByRole("complementary", { name: "Artifact inspector" }),
  ).toBeTruthy();

  // Open Find in Chat -> Escape from Find/center/unfocused body closes Find BEFORE stepping back to Chat details.
  await user.click(screen.getByRole("button", { name: /^Find in Chat/i }));
  expect(screen.getByRole("searchbox", { name: "Find in Chat" })).toBeTruthy();
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(screen.queryByRole("searchbox", { name: "Find in Chat" })).toBeNull();
  expect(
    screen.getByRole("complementary", { name: "Artifact inspector" }),
  ).toBeTruthy();

  // Next Escape inside inspector steps back to Chat details.
  const closeInspectorBtn = within(inspector).getByRole("button", {
    name: "Close Artifact inspector",
  });
  closeInspectorBtn.focus();
  fireEvent.keyDown(closeInspectorBtn, { key: "Escape" });
  expect(
    await screen.findByRole("complementary", { name: "Chat details" }),
  ).toBeTruthy();
});

test("compact drawer Send review closes drawer and moves focus to un-inert main composer", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  const { workspace, layout } = await openChat("Inspector conversation", 1200);

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  await screen.findByRole("complementary", { name: "Artifact inspector" });

  resize(workspace, 784);
  if (layout) resize(layout, 736);
  const drawer = await screen.findByRole("dialog", {
    name: "Artifact inspector",
  });
  await user.click(
    await within(drawer).findByRole("button", {
      name: "Add review comment on line 1",
    }),
  );
  const draftInput = within(drawer).getByLabelText("Review comment for line 1");
  draftInput.focus();
  await user.keyboard("Extract helper");
  await user.click(within(drawer).getByRole("button", { name: "Add comment" }));

  await user.click(within(drawer).getByRole("button", { name: "Send review" }));
  await waitFor(() =>
    expect(
      screen.queryByRole("dialog", { name: "Artifact inspector" }),
    ).toBeNull(),
  );
  const mainComposer = screen.getByRole("textbox") as HTMLTextAreaElement;
  await waitFor(() => expect(document.activeElement).toBe(mainComposer));
  expect(mainComposer.value).toContain("Extract helper");
});

test("unfocused Escape on document.body or outer shell landmark cascades from maximized inspector to docked inspector to Chat details without stealing outside inputs", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  const { layout } = await openChat("Inspector conversation");
  expect(layout).toBeTruthy();

  const rail = await screen.findByRole("complementary", {
    name: "Chat details",
  });
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
  const inspector = await screen.findByRole("complementary", {
    name: "Artifact inspector",
  });
  await user.click(
    within(inspector).getByRole("button", { name: "Maximize inspector" }),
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
    await screen.findByRole("complementary", { name: "Artifact inspector" }),
  ).toBeTruthy();

  fireEvent.keyDown(document.body, { key: "Escape" });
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
          name: "Artifact inspector",
        });
        fireEvent.change(screen.getByRole("textbox"), {
          target: { value: "Follow-up" },
        });
        if (layout === "maximized")
          await user.click(
            within(inspector).getByRole("button", {
              name: "Maximize inspector",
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
    name: "Artifact inspector",
  });
  fireEvent.change(screen.getByRole("textbox"), {
    target: { value: "Follow-up" },
  });
  if (layout === "maximized")
    await user.click(
      within(inspector).getByRole("button", { name: "Maximize inspector" }),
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
