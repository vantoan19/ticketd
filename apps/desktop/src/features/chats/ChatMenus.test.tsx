// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { StatusLineContext } from "@/components/ui/use-status-line";
import { workspaceClient } from "@/lib/api/workspace";
import { fileManagerName } from "@/lib/platform";
import { SettingsNavigation } from "@/lib/settings-navigation";
import {
  AllTicketsNavigation,
  TicketNavigation,
} from "@/features/tickets/navigation";
import { ChatMoreMenu } from "./ChatActionsMenu";
import { ChatQueueSection } from "./ActivityDock";
import { FolderGroup } from "./ChatContext";
import { ChatFileTabs } from "./ChatFileTabs";
import { QueuedRows } from "./chat-menus";
import { RecordChip } from "./LinkPicker";
import { RightChatSidebar } from "./RightChatSidebar";
import { SubAgentTree, type AgentTreeState } from "./SubAgentTree";
import { FileRow } from "./TurnReports";
import {
  ChatClientContext,
  type ChatState,
  type TranscriptItem,
} from "./client";
import { chatState, createMockChatClient } from "./mock-client";
import { agentBranches } from "./sub-agents";
import { deepApprovalChat } from "./sub-agent-part-fixtures";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";

const written: string[] = [];
const shown: { message: string; undo?: unknown; tone?: string }[] = [];
const statusLine = {
  show: (message: { message: string; undo?: unknown; tone?: string }) => {
    shown.push(message);
  },
  dismiss: () => {},
  setInset: () => {},
  setAbove: () => {},
};

beforeEach(() => {
  written.length = 0;
  shown.length = 0;
  vi.stubGlobal("navigator", {
    ...navigator,
    clipboard: {
      writeText: (text: string) => {
        written.push(text);
        return Promise.resolve();
      },
    },
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function withStatus(node: React.ReactNode, client = createMockChatClient()) {
  return (
    <StatusLineContext value={statusLine}>
      <ChatClientContext value={client}>{node}</ChatClientContext>
    </StatusLineContext>
  );
}
const menu = (name: string) => screen.getByRole("menu", { name });
const rows = (name: string) =>
  within(menu(name))
    .getAllByRole("menuitem")
    .map((item) => item.textContent);

function tabsFixture(client = createMockChatClient()) {
  const store = createOwnerTabsRegistry().forOwner({ kind: "chat", id: "c1" });
  act(() => {
    store.open(
      { kind: "diff", path: "/repo/src/a.ts", title: "a.ts" },
      { keep: true },
    );
    store.open(
      { kind: "image", path: "pic.png", title: "pic.png" },
      { keep: true },
    );
    store.open(
      {
        kind: "output",
        id: "o1",
        title: "Build",
        output: { command: "npm run build", text: "ok", wrap: true },
      },
      { keep: true },
    );
  });
  render(
    withStatus(
      <ChatFileTabs
        chatId="c1"
        conversation="Main Chat"
        folder="/repo"
        store={store}
        onReturn={() => {}}
      >
        <p>Transcript</p>
      </ChatFileTabs>,
      client,
    ),
  );
  return store;
}

test("a file tab menu closes tabs and copies and reveals its path", async () => {
  const reveal = vi.spyOn(workspaceClient, "reveal").mockResolvedValue();
  const client = createMockChatClient();
  const openFile = vi.spyOn(client, "openFile");
  const store = tabsFixture(client);
  fireEvent.contextMenu(screen.getByRole("tab", { name: "pic.png" }));
  expect(rows("pic.png tab actions")).toEqual([
    "Close tab",
    "Close other tabs",
    "Close tabs to the right",
    `Show in ${fileManagerName()}`,
    "Copy path",
  ]);
  fireEvent.click(
    screen.getByRole("menuitem", { name: `Show in ${fileManagerName()}` }),
  );
  expect(openFile).toHaveBeenCalledWith("c1", "/repo/pic.png", true);
  expect(reveal).not.toHaveBeenCalled();
  fireEvent.contextMenu(screen.getByRole("tab", { name: "pic.png" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Copy path" }));
  await vi.waitFor(() => expect(written).toEqual(["/repo/pic.png"]));
  await vi.waitFor(() => expect(shown.at(-1)?.message).toBe("Copied path"));

  fireEvent.contextMenu(screen.getByRole("tab", { name: "pic.png" }));
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Close tabs to the right" }),
  );
  expect(store.snapshot().open.map((tab) => tab.title)).toEqual([
    "a.ts",
    "pic.png",
  ]);

  fireEvent.contextMenu(screen.getByRole("tab", { name: "pic.png" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Close other tabs" }));
  expect(store.snapshot().open.map((tab) => tab.title)).toEqual(["pic.png"]);

  fireEvent.contextMenu(screen.getByRole("tab", { name: "pic.png" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Close tab" }));
  expect(store.snapshot().open).toEqual([]);
});

test("a log tab has no path rows", () => {
  tabsFixture();
  fireEvent.contextMenu(screen.getByRole("tab", { name: "Build" }));
  expect(rows("Build tab actions")).toEqual([
    "Close tab",
    "Close other tabs",
    "Close tabs to the right",
  ]);
});

test("the Main Chat tab cannot close and shows no key", () => {
  const store = tabsFixture();
  fireEvent.contextMenu(screen.getByRole("tab", { name: "Main Chat" }));
  const close = screen.getByRole("menuitem", { name: "Close tab" });
  expect(close.getAttribute("aria-disabled")).toBe("true");
  expect(close.textContent).toContain("Main Chat always stays open.");
  expect(menu("Main Chat tab actions").textContent).not.toContain("⌘W");
  fireEvent.click(screen.getByRole("menuitem", { name: "Close other tabs" }));
  expect(store.snapshot().open).toEqual([]);
});

function agentsFixture() {
  const { chat, items = [] } = deepApprovalChat();
  const done: TranscriptItem = {
    id: "r1",
    at: "2026-01-01T00:00:00Z",
    kind: "response",
    text: "Scheduling is fine.",
    state: "complete",
    owner: "review-1",
  } as TranscriptItem;
  const all = [...items, done];
  const select = vi.fn();
  const state: AgentTreeState = {
    filter: "all",
    showEarlier: true,
    earlierTasks: new Set(),
  };
  render(
    withStatus(
      <SubAgentTree
        chat={chat}
        items={all}
        branches={agentBranches(chat.sub_agents, all).branches}
        selected={null}
        select={select}
        openFile={() => {}}
        state={state}
        setState={() => {}}
      />,
    ),
  );
  return select;
}

test("a finished sub-agent offers its transcript and its final response", async () => {
  const select = agentsFixture();
  fireEvent.contextMenu(
    screen.getByRole("button", { name: /^Review request scheduling,/ }),
  );
  expect(rows("Review request scheduling actions")).toEqual([
    "Show transcript↵",
    "Copy final response",
  ]);
  fireEvent.click(
    screen.getByRole("menuitem", { name: /Copy final response/ }),
  );
  await vi.waitFor(() => expect(written).toEqual(["Scheduling is fine."]));
  fireEvent.contextMenu(
    screen.getByRole("button", { name: /^Review request scheduling,/ }),
  );
  fireEvent.click(screen.getByRole("menuitem", { name: /Show transcript/ }));
  expect(select).toHaveBeenCalledWith("review-1");
});

test("a running sub-agent that waits offers Go to approval and cannot copy yet", () => {
  const select = agentsFixture();
  fireEvent.contextMenu(
    screen.getByRole("button", { name: /^Check edge-case clock skew,/ }),
  );
  expect(rows("Check edge-case clock skew actions")).toEqual([
    "Show transcript↵",
    "Go to approval",
    "Copy final responseAvailable when it finishes.",
  ]);
  expect(
    screen
      .getByRole("menuitem", { name: /Copy final response/ })
      .getAttribute("aria-disabled"),
  ).toBe("true");
  fireEvent.click(screen.getByRole("menuitem", { name: "Go to approval" }));
  expect(select).toHaveBeenCalledWith("review-5");
});

test("a sub-agent with linked tickets offers Open beside Chat and skips trashed ones", () => {
  const openTicket = vi.fn();
  const base = deepApprovalChat().chat;
  const targetAgent = base.sub_agents[0];
  if (!targetAgent) throw new Error("expected a fixture sub-agent");
  const chat: ChatState = {
    ...base,
    sub_agents: [
      {
        ...targetAgent,
        linked_tickets: [
          {
            id: "t1",
            reference: "T-UB622",
            title: "Chat menus",
            status: "todo",
            trashed: false,
          },
          {
            id: "t2",
            reference: "T-OLD",
            title: "Trashed ticket",
            status: "todo",
            trashed: true,
          },
        ],
      },
    ],
  };
  const state: AgentTreeState = {
    filter: "all",
    showEarlier: true,
    earlierTasks: new Set(),
  };
  render(
    withStatus(
      <TicketNavigation value={openTicket}>
        <SubAgentTree
          chat={chat}
          items={[]}
          branches={agentBranches(chat.sub_agents, []).branches}
          selected={null}
          select={() => {}}
          openFile={() => {}}
          state={state}
          setState={() => {}}
        />
      </TicketNavigation>,
    ),
  );
  fireEvent.contextMenu(
    screen.getByRole("button", {
      name: new RegExp(`^${targetAgent.title},`),
    }),
  );
  expect(rows(`${targetAgent.title} actions`)).toEqual([
    "Show transcript↵",
    "Open T-UB622 beside Chat",
    "Copy final responseIt gave none.",
  ]);
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Open T-UB622 beside Chat" }),
  );
  expect(openTicket).toHaveBeenCalledWith("T-UB622");
});

test("a changed file offers a Chat tab, its relative path and Finder", async () => {
  const reveal = vi.spyOn(workspaceClient, "reveal").mockResolvedValue();
  const onPreview = vi.fn();
  render(
    withStatus(
      <ul>
        <FileRow
          file={{
            path: "src/app.ts",
            open_path: "/repo/src/app.ts",
            kind: "modified",
            confirmed: true,
          }}
          reportId="t1"
          onOpen={async () => {}}
          onPreview={onPreview}
        />
      </ul>,
    ),
  );
  const target = screen.getByRole("button", { name: /src\/app\.ts/ });
  fireEvent.contextMenu(target);
  expect(rows("src/app.ts actions")).toEqual([
    "Open in Chat tab",
    "Copy relative path",
    `Show in ${fileManagerName()}`,
  ]);
  fireEvent.click(screen.getByRole("menuitem", { name: "Open in Chat tab" }));
  expect(onPreview).toHaveBeenCalledWith(
    expect.objectContaining({ kind: "diff", path: "/repo/src/app.ts" }),
  );
  fireEvent.contextMenu(target);
  fireEvent.click(
    screen.getByRole("menuitem", { name: `Show in ${fileManagerName()}` }),
  );
  expect(reveal).toHaveBeenCalledWith("/repo/src/app.ts");
  fireEvent.contextMenu(target);
  fireEvent.click(screen.getByRole("menuitem", { name: "Copy relative path" }));
  await vi.waitFor(() => expect(written).toEqual(["src/app.ts"]));
});

test("the Chat's folder offers Finder, path, branch and Manage worktrees", async () => {
  const reveal = vi.spyOn(workspaceClient, "reveal").mockResolvedValue();
  const navigate = vi.fn();
  const chat: ChatState = chatState({
    id: "c1",
    title: "Chat",
    folder: {
      path: "/wt/feat",
      name: "feat",
      branch: { kind: "branch", name: "feat/menus" },
    },
  });
  render(
    <SettingsNavigation value={navigate}>
      {withStatus(<FolderGroup chat={chat} />)}
    </SettingsNavigation>,
  );
  fireEvent.contextMenu(screen.getByRole("region", { name: "Folder" }));
  const name = screen.getByRole("menu").getAttribute("aria-label") ?? "";
  expect(rows(name)).toEqual([
    `Show in ${fileManagerName()}`,
    "Copy path",
    "Copy branch name",
    "Manage worktrees…",
  ]);
  fireEvent.click(
    screen.getByRole("menuitem", { name: `Show in ${fileManagerName()}` }),
  );
  expect(reveal).toHaveBeenCalledWith("/wt/feat");
  fireEvent.contextMenu(screen.getByRole("region", { name: "Folder" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Copy branch name" }));
  await vi.waitFor(() => expect(written).toEqual(["feat/menus"]));
  fireEvent.contextMenu(screen.getByRole("region", { name: "Folder" }));
  fireEvent.click(screen.getByRole("menuitem", { name: /Manage worktrees/ }));
  expect(navigate).toHaveBeenCalledWith("files");
});

const ticket = {
  kind: "ticket" as const,
  id: "t1",
  reference: "T-UB622",
  title: "Chat menus",
  status: "todo",
};

test("a linked ticket chip opens beside the Chat, copies and removes", async () => {
  const beside = vi.fn();
  const all = vi.fn();
  const remove = vi.fn();
  render(
    withStatus(
      <TicketNavigation value={beside}>
        <AllTicketsNavigation value={all}>
          <RecordChip record={ticket} onRemove={remove} />
        </AllTicketsNavigation>
      </TicketNavigation>,
    ),
  );
  const chip = () => screen.getByRole("button", { name: /^Open T-UB622/ });
  fireEvent.contextMenu(chip());
  expect(rows("T-UB622 actions")).toEqual([
    "Open beside Chat↵",
    "Open in All tickets",
    "Copy reference",
    "Copy Markdown link",
    "Remove link",
  ]);
  fireEvent.click(screen.getByRole("menuitem", { name: /Open beside Chat/ }));
  expect(beside).toHaveBeenCalledWith("T-UB622");
  fireEvent.contextMenu(chip());
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Open in All tickets" }),
  );
  expect(all).toHaveBeenCalledWith("T-UB622");
  fireEvent.contextMenu(chip());
  fireEvent.click(screen.getByRole("menuitem", { name: "Copy Markdown link" }));
  await vi.waitFor(() =>
    expect(written).toEqual(["[T-UB622 Chat menus](ticketd://ticket/T-UB622)"]),
  );
  fireEvent.contextMenu(chip());
  const removeRow = screen.getByRole("menuitem", { name: "Remove link" });
  expect(removeRow.getAttribute("data-variant")).toBe("destructive");
  fireEvent.click(removeRow);
  expect(remove).toHaveBeenCalledOnce();
});

function queueSection(
  overrides: Partial<ChatState["queue"][number]>[],
  chatOverrides: Omit<Parameters<typeof chatState>[0], "id" | "title"> = {},
  handlers = {},
) {
  const chat = chatState({
    id: "c1",
    title: "Chat",
    activity: "idle",
    queue: overrides.map((each, index) => ({
      id: `q${index + 1}`,
      text: `message ${index + 1}`,
      ...each,
    })),
    ...chatOverrides,
  });
  const props = {
    onSendNow: vi.fn(async () => {}),
    onEdit: vi.fn(),
    onRemove: vi.fn(),
    onReorder: vi.fn(async () => {}),
    onResume: vi.fn(),
    ...handlers,
  };
  render(
    withStatus(
      <ChatQueueSection
        chat={chat}
        queueEdits={[]}
        draftLocked={false}
        {...props}
      />,
    ),
  );
  return props;
}

test("a queued message that a Design sent cannot be edited, only removed", () => {
  queueSection([{ from_design: true }]);
  const row = screen.getByRole("group", { name: "message 1" });
  expect(
    screen.queryByRole("button", { name: "Edit in the message box" }),
  ).toBeNull();
  fireEvent.contextMenu(row);
  expect(rows("Queued message actions")).toEqual([
    "Send now",
    "Remove from queue",
  ]);
});

test("a queued message offers Send now, Edit, Move and Remove", () => {
  const props = queueSection([{}, {}]);
  const first = screen.getByRole("group", { name: "message 1" });
  fireEvent.contextMenu(first);
  expect(rows("Queued message actions")).toEqual([
    "Send now",
    "Edit in the message box",
    "Move up",
    "Move down",
    "Remove from queue",
  ]);
  expect(
    screen
      .getByRole("menuitem", { name: "Move up" })
      .getAttribute("aria-disabled"),
  ).toBe("true");
  fireEvent.click(screen.getByRole("menuitem", { name: "Move down" }));
  expect(props.onReorder).toHaveBeenCalledWith(["q1", "q2"], ["q2", "q1"]);
  fireEvent.contextMenu(first);
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Edit in the message box" }),
  );
  expect(props.onEdit).toHaveBeenCalledWith("q1");
  fireEvent.contextMenu(first);
  const remove = screen.getByRole("menuitem", { name: "Remove from queue" });
  expect(remove.getAttribute("data-variant")).toBe("destructive");
  fireEvent.click(remove);
  expect(props.onRemove).toHaveBeenCalledWith("q1");
});

test("a steerable queued message offers Steer now during a live turn", () => {
  const props = queueSection([{}], {
    activity: "working",
    steering: {
      available: true,
      images_refused: false,
      effect: "steers the current turn",
    },
  });
  const first = screen.getByRole("group", { name: "message 1" });
  fireEvent.contextMenu(first);
  expect(rows("Queued message actions")).toEqual([
    "Steer now",
    "Edit in the message box",
    "Remove from queue",
  ]);
  fireEvent.click(screen.getByRole("menuitem", { name: "Steer now" }));
  expect(props.onSendNow).toHaveBeenCalledWith("q1");
});

test("QueuedRows omits the leading separator when Remove from queue is the only row", () => {
  const { container } = render(
    <ContextMenuTarget
      label="Empty queue actions"
      menu={() => (
        <QueuedRows
          canSendNow={false}
          canEdit={false}
          canRemove
          move={undefined}
          onSendNow={() => {}}
          onEdit={() => {}}
          onRemove={() => {}}
        />
      )}
    >
      <div role="row" aria-label="Queued item" />
    </ContextMenuTarget>,
  );
  fireEvent.contextMenu(
    container.querySelector('[role="row"][aria-label="Queued item"]')!,
  );
  const menu = screen.getByRole("menu", { name: "Empty queue actions" });
  expect(
    menu.querySelector('[data-slot="dropdown-menu-separator"]'),
  ).toBeNull();
  expect(rows("Empty queue actions")).toEqual(["Remove from queue"]);
});

test("RightChatSidebar offers right-click menus on changed files, folder and linked records", async () => {
  const onPreview = vi.fn();
  const beside = vi.fn();
  const all = vi.fn();
  const navigate = vi.fn();
  const chat = chatState({
    id: "c1",
    title: "Chat",
    folder: {
      path: "/wt/feat",
      name: "feat",
      branch: { kind: "branch", name: "feat/menus" },
    },
    links: [ticket],
  });
  const filesItem: TranscriptItem = {
    id: "f1",
    turn_id: "turn-1",
    state: "ended",
    at: "2026-01-01T00:00:00Z",
    kind: "files",
    files: [
      {
        path: "src/app.ts",
        open_path: "/wt/feat/src/app.ts",
        kind: "modified",
        confirmed: true,
      },
    ],
  };
  const client = createMockChatClient({ chats: [{ chat }] });
  render(
    <StatusLineContext value={statusLine}>
      <ChatClientContext value={client}>
        <SettingsNavigation value={navigate}>
          <TicketNavigation value={beside}>
            <AllTicketsNavigation value={all}>
              <RightChatSidebar
                id="rail"
                snapshot={{ chat, items: [filesItem], cursor: 0 }}
                branches={[]}
                selected={null}
                select={() => {}}
                close={() => {}}
                open
                beside={false}
                inspecting={false}
                openedFromDetails={false}
                compact={false}
                maximized={false}
                drawerHost={null}
                returnFocus={{ current: null }}
                tabStore={createOwnerTabsRegistry().forOwner({
                  kind: "chat",
                  id: "c1",
                })}
                onPreview={onPreview}
                onBackToDetails={() => {}}
                onToggleMaximize={() => {}}
                onCloseInspector={() => {}}
              />
            </AllTicketsNavigation>
          </TicketNavigation>
        </SettingsNavigation>
      </ChatClientContext>
    </StatusLineContext>,
  );
  fireEvent.contextMenu(screen.getByRole("button", { name: /src\/app\.ts/ }));
  expect(rows("src/app.ts actions")).toEqual([
    "Open in Chat tab",
    "Copy relative path",
    `Show in ${fileManagerName()}`,
  ]);
  fireEvent.click(screen.getByRole("menuitem", { name: "Open in Chat tab" }));
  expect(onPreview).toHaveBeenCalledWith(
    {
      kind: "turn-changes",
      path: "/wt/feat/src/app.ts",
      scope: JSON.stringify([null, "turn-1"]),
      title: "Turn Changes",
      toolId: "f1",
    },
    undefined,
  );

  fireEvent.contextMenu(screen.getByRole("button", { name: /^feat, Local/ }));
  const folderMenu = screen.getByRole("menu").getAttribute("aria-label") ?? "";
  expect(rows(folderMenu)).toEqual([
    `Show in ${fileManagerName()}`,
    "Copy path",
    "Copy branch name",
    "Manage worktrees…",
  ]);
  fireEvent.click(screen.getByRole("menuitem", { name: /Manage worktrees/ }));
  expect(navigate).toHaveBeenCalledWith("files");

  fireEvent.contextMenu(screen.getByRole("button", { name: /^Open T-UB622/ }));
  expect(rows("T-UB622 actions")).toEqual([
    "Open beside Chat↵",
    "Open in All tickets",
    "Copy reference",
    "Copy Markdown link",
    "Remove link",
  ]);
  fireEvent.click(
    screen.getByRole("menuitem", { name: "Open in All tickets" }),
  );
  expect(all).toHaveBeenCalledWith("T-UB622");

  fireEvent.contextMenu(screen.getByRole("button", { name: /^Open T-UB622/ }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Remove link" }));
  await vi.waitFor(() =>
    expect(shown.at(-1)?.message).toBe("Removed the link to T-UB622"),
  );
  expect(typeof shown.at(-1)?.undo).toBe("function");
});

test("ChatMoreMenu in header mode reserves the indicator column across Find in Chat and Transcript detail", () => {
  const noop = () => {};
  render(
    withStatus(
      <ChatMoreMenu
        open
        label="Chat actions"
        onFind={noop}
        actions={{
          chat: {
            id: "c1",
            title: "Header chat",
            retention: "active",
            muted: false,
            pinned: false,
            unseen: false,
          },
          markRead: noop,
          mute: noop,
          pin: noop,
          rename: noop,
          link: noop,
          archive: noop,
          trash: noop,
          closeFocus: noop,
          dialog: null,
        }}
      />,
    ),
  );
  const findItem = screen.getByRole("menuitem", { name: /Find in Chat/ });
  expect(findItem.className).toContain("pr-7.5");
  expect(screen.getByRole("menuitemradio", { name: "Summary" })).toBeTruthy();
});
