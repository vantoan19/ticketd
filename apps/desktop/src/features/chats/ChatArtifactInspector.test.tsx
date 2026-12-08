// @vitest-environment jsdom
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
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { ChatClientContext } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { claudeTasks } from "@/features/chats/background-task-fixtures";
import {
  chatState,
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";
import { useChatFeature } from "@/features/chats/use-chats";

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

  // Open changed file diff from Chat details rail.
  await user.click(
    within(rail).getByRole("button", { name: /Open src\/storage\.rs/i }),
  );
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
  expect(inspector.querySelector(".inspect-footer")).toBeTruthy();

  const switcher = inspector.querySelector(
    ".diff-file-switcher",
  ) as HTMLElement;
  expect(switcher).toBeTruthy();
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
  await user.click(
    within(inspector).getByRole("button", { name: "Maximize inspector" }),
  );

  const layout = document.querySelector(".chat-layout")!;
  const centerPane = layout.querySelector(":scope > .chat-pane")!;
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

test("Chats list auto-collapses under 1440px while inspecting and restores when closing, preserving draft across 1440 <-> 1024 <-> 480", async () => {
  const user = userEvent.setup();
  setup(inspectorChat());
  const { workspace, layout } = await openChat("Inspector conversation", 1280);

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
    await screen.findByRole("button", { name: "Expand Chat list" }),
  ).toBeTruthy();

  // Resize into drawer mode (1024px -> 480px) and verify Maximize is hidden and draft persists.
  resize(workspace, 480);
  if (layout) resize(layout, 480);
  const drawer = await screen.findByRole("dialog", {
    name: "Artifact inspector",
  });
  expect(
    within(drawer).queryByRole("button", { name: /Maximize inspector/i }),
  ).toBeNull();
  expect(
    document.querySelector<HTMLTextAreaElement>(
      ".chat-layout > .chat-pane textarea",
    )?.value,
  ).toBe("Keep across resizes");

  // Resize back to 1280px and close inspector: list restores expanded!
  resize(workspace, 1280);
  if (layout) resize(layout, 1020);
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
  expect(
    document.querySelector<HTMLTextAreaElement>(
      ".chat-layout > .chat-pane textarea",
    )?.value,
  ).toBe("Keep across resizes");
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
