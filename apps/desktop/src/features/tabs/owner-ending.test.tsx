// @vitest-environment jsdom
import { useRef } from "react";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { StatusLineContext } from "@/components/ui/use-status-line";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { useChatActions } from "@/features/chats/use-chat-actions";
import { useTicketTrash } from "@/features/tickets/use-ticket-trash";
import { BridgeFailure } from "@/lib/api/bridge-failure";
import type { MainObjectOwner } from "@/lib/api/bindings/MainObjectOwner";
import type { TerminalInfo } from "@/lib/api/bindings/TerminalInfo";
import { client as ticketClient, type Ticket } from "@/lib/api/client";
import { plansClient, type Plan } from "@/lib/api/plans";
import {
  mainObjectKey,
  readMainObjectTabs,
  writeMainObjectTabs,
} from "@/features/tabs/tabs-storage";
import { parseTabTarget, tabKey } from "./owner-tabs";
import {
  OwnerEndingProvider,
  useOwnerEndingGuard,
  type OwnerEndingSessionClient,
} from "./owner-ending";
import {
  usePlanArchive,
  type PlanViewState,
} from "@/features/plans/usePlanView";

/** Saves one Terminal tab for `owner` the way the tab store persists it. */
function saveTerminalTab(
  owner: MainObjectOwner,
  tab: { terminalId: string; cwd: string; title: string },
) {
  writeMainObjectTabs(mainObjectKey(owner.kind, owner.id), {
    open: true,
    active: tab.terminalId,
    tabs: [
      {
        key: tab.terminalId,
        preview: false,
        target: { kind: "terminal", ...tab },
      },
    ],
  });
}

function savedTerminalTabs(owner: MainObjectOwner) {
  return (
    readMainObjectTabs(
      mainObjectKey(owner.kind, owner.id),
      parseTabTarget,
      tabKey,
    )?.tabs ?? []
  );
}

const statusLine = {
  show: vi.fn(),
  dismiss: vi.fn(),
  setInset: vi.fn(),
  setAbove: vi.fn(),
};

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.restoreAllMocks();
  statusLine.show.mockReset();
  statusLine.dismiss.mockReset();
});

function makeRunningTerminal(
  owner: MainObjectOwner,
  id: string,
  title: string,
  shellName = "zsh",
): TerminalInfo {
  return {
    id,
    owner,
    folder: "/Users/alex/Projects/ticketd",
    shell_name: shellName,
    title,
    status: { kind: "running" },
    hidden_from_agents: false,
    order: 1,
  };
}

function createFakeSessionClient(
  initialTerminals: TerminalInfo[] = [],
  options: { browserUnsupported?: boolean } = {},
) {
  const terminals = [...initialTerminals];
  const closedOwners: MainObjectOwner[] = [];
  const closedBrowserOwners: MainObjectOwner[] = [];

  const sessionClient: OwnerEndingSessionClient = {
    runningTerminalsForOwner: vi.fn(async (owner) =>
      terminals.filter(
        (terminal) =>
          terminal.owner.kind === owner.kind &&
          terminal.owner.id === owner.id &&
          terminal.status.kind === "running",
      ),
    ),
    closeOwnerTerminals: vi.fn(async (owner) => {
      closedOwners.push(owner);
      let count = 0;
      for (let i = terminals.length - 1; i >= 0; i--) {
        const entry = terminals[i];
        if (
          entry &&
          entry.owner.kind === owner.kind &&
          entry.owner.id === owner.id
        ) {
          terminals.splice(i, 1);
          count += 1;
        }
      }
      return count;
    }),
    closeOwnerBrowserTabs: vi.fn(async (owner) => {
      closedBrowserOwners.push(owner);
      if (options.browserUnsupported) {
        throw new BridgeFailure(
          "unsupported",
          "Browser tabs are not supported on Linux.",
        );
      }
      return 1;
    }),
  };

  return {
    sessionClient,
    terminals,
    closedOwners,
    closedBrowserOwners,
  };
}

function GuardHarness({
  owner,
  name,
  action,
  sessionClient,
  onProceed,
}: {
  owner: MainObjectOwner;
  name?: string;
  action: "archive" | "trash";
  sessionClient: OwnerEndingSessionClient;
  onProceed: () => void;
}) {
  const guard = useOwnerEndingGuard({ client: sessionClient });
  return (
    <>
      <button
        type="button"
        onClick={() => {
          void guard.guard({ owner, name, action }, onProceed);
        }}
      >
        Trigger
      </button>
      {guard.dialog}
    </>
  );
}

describe("OwnerEndingDialog & useOwnerEndingGuard", () => {
  it("shows running-terminal warning for Chat Archive; Cancel preserves everything and Confirm closes only that owner", async () => {
    const chatA: MainObjectOwner = { kind: "chat", id: "chat-a" };
    const chatB: MainObjectOwner = { kind: "chat", id: "chat-b" };

    saveTerminalTab(chatA, {
      terminalId: "tab-a1",
      cwd: "/repo/a",
      title: "npm run dev",
    });
    saveTerminalTab(chatB, {
      terminalId: "tab-b1",
      cwd: "/repo/b",
      title: "cargo watch",
    });

    const fake = createFakeSessionClient([
      makeRunningTerminal(chatA, "term-a1", "npm run dev"),
      makeRunningTerminal(chatB, "term-b1", "cargo watch"),
    ]);
    const onProceed = vi.fn();

    render(
      <GuardHarness
        owner={chatA}
        name="Fix the cache after sign-in"
        action="archive"
        sessionClient={fake.sessionClient}
        onProceed={onProceed}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Trigger" }));

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Archive this Chat?")).toBeTruthy();
    expect(
      within(dialog).getByText("Fix the cache after sign-in"),
    ).toBeTruthy();
    expect(within(dialog).getByText("1 terminal is running")).toBeTruthy();
    expect(
      within(dialog).getByText("This will stop npm run dev for this Chat."),
    ).toBeTruthy();

    // Cancel preserves terminals, Browser tabs, persisted storage, and does not archive.
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
    expect(onProceed).not.toHaveBeenCalled();
    expect(fake.closedOwners).toEqual([]);
    expect(fake.closedBrowserOwners).toEqual([]);
    expect(fake.terminals).toHaveLength(2);
    expect(savedTerminalTabs(chatA)).toHaveLength(1);

    // Re-open and Confirm: closes ONLY chatA terminals + Browser tabs, clears chatA persisted tabs, proceeds.
    fireEvent.click(screen.getByRole("button", { name: "Trigger" }));
    const confirmDialog = await screen.findByRole("dialog");
    fireEvent.click(
      within(confirmDialog).getByRole("button", { name: "Archive Chat" }),
    );

    await waitFor(() => {
      expect(onProceed).toHaveBeenCalledTimes(1);
    });
    expect(fake.closedOwners).toEqual([chatA]);
    expect(fake.closedBrowserOwners).toEqual([chatA]);
    expect(savedTerminalTabs(chatA)).toEqual([]);
    // chatB is completely untouched.
    expect(fake.terminals.map((t) => t.id)).toEqual(["term-b1"]);
    expect(savedTerminalTabs(chatB)).toHaveLength(1);
  });

  it("formats multiple running terminals and persisted Browser tab counts, and catches Linux unsupported cleanly", async () => {
    const owner: MainObjectOwner = { kind: "plan", id: "plan-1" };
    writeMainObjectTabs(mainObjectKey(owner.kind, owner.id), {
      open: true,
      active: "b1",
      tabs: [
        {
          key: "b1",
          preview: false,
          target: { kind: "browser", url: "http://localhost:5174" },
        },
      ],
    });
    const fake = createFakeSessionClient(
      [
        makeRunningTerminal(owner, "t1", "npm run dev"),
        makeRunningTerminal(owner, "t2", "zsh"),
      ],
      { browserUnsupported: true },
    );
    const onProceed = vi.fn();

    render(
      <GuardHarness
        owner={owner}
        name="Release v1"
        action="archive"
        sessionClient={fake.sessionClient}
        onProceed={onProceed}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Trigger" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Archive this Plan?")).toBeTruthy();
    expect(within(dialog).getByText("2 terminals are running")).toBeTruthy();
    expect(
      within(dialog).getByText(
        "This will stop npm run dev and zsh and close the Browser tab for this Plan.",
      ),
    ).toBeTruthy();

    fireEvent.click(
      within(dialog).getByRole("button", { name: "Archive Plan" }),
    );
    await waitFor(() => {
      expect(onProceed).toHaveBeenCalledTimes(1);
    });
    expect(fake.closedBrowserOwners).toEqual([owner]);
  });

  it("silently closes Browser tabs and clears persisted tabs when zero terminals are running", async () => {
    const owner: MainObjectOwner = { kind: "ticket", id: "T-UB900" };
    writeMainObjectTabs(mainObjectKey(owner.kind, owner.id), {
      open: true,
      active: "b1",
      tabs: [
        {
          key: "b1",
          preview: false,
          target: { kind: "browser", url: "https://example.com" },
        },
      ],
    });
    const fake = createFakeSessionClient([]);
    const onProceed = vi.fn();

    render(
      <GuardHarness
        owner={owner}
        name="Fix button padding"
        action="trash"
        sessionClient={fake.sessionClient}
        onProceed={onProceed}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Trigger" }));
    await waitFor(() => {
      expect(onProceed).toHaveBeenCalledTimes(1);
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(fake.closedOwners).toEqual([]);
    expect(fake.closedBrowserOwners).toEqual([owner]);
    expect(
      localStorage.getItem(`ticketd.tabs-panel.object.v1:ticket:T-UB900`),
    ).toBeNull();
  });

  it("protects Ticket Move to Trash via useTicketTrash and leaves Restore and status Done untouched", async () => {
    const ticketOwner: MainObjectOwner = { kind: "ticket", id: "T-UB412" };
    saveTerminalTab(ticketOwner, {
      terminalId: "ticket-term-1",
      cwd: "/repo/ticketd",
      title: "vitest",
    });
    const fake = createFakeSessionClient([
      makeRunningTerminal(ticketOwner, "pty-t1", "vitest"),
    ]);

    const fakeTicket = {
      id: "ticket-uuid-1",
      reference: "T-UB412",
      title: "Fix sign-in cache",
      status: "In progress",
      trashed: false,
    } as Ticket;
    const setTrashedSpy = vi
      .spyOn(ticketClient, "setTrashed")
      .mockResolvedValue({ ...fakeTicket, trashed: true });
    const changeTicketSpy = vi
      .spyOn(ticketClient, "changeTicket")
      .mockResolvedValue({ ...fakeTicket, status: "Done" });
    const changed = vi.fn(async () => {});

    function TicketTrashHarness() {
      const trash = useTicketTrash(changed);
      return (
        <>
          <button
            type="button"
            onClick={() =>
              void trash.setTrashed("T-UB412", true, {
                title: "Fix sign-in cache",
              })
            }
          >
            Trash ticket
          </button>
          <button
            type="button"
            onClick={() => void trash.setTrashed("T-UB412", false)}
          >
            Restore ticket
          </button>
          <button
            type="button"
            onClick={() =>
              void ticketClient.changeTicket("T-UB412", { status: "Done" })
            }
          >
            Mark Done
          </button>
          {trash.dialog}
        </>
      );
    }

    render(
      <StatusLineContext value={statusLine}>
        <OwnerEndingProvider client={fake.sessionClient}>
          <TicketTrashHarness />
        </OwnerEndingProvider>
      </StatusLineContext>,
    );

    // Status change to Done NEVER triggers owner-ending and leaves terminals running.
    fireEvent.click(screen.getByRole("button", { name: "Mark Done" }));
    await waitFor(() => {
      expect(changeTicketSpy).toHaveBeenCalledWith("T-UB412", {
        status: "Done",
      });
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(fake.terminals).toHaveLength(1);
    expect(savedTerminalTabs(ticketOwner)).toHaveLength(1);

    // Restore NEVER triggers owner-ending.
    fireEvent.click(screen.getByRole("button", { name: "Restore ticket" }));
    await waitFor(() => {
      expect(setTrashedSpy).toHaveBeenCalledWith("T-UB412", false);
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(fake.terminals).toHaveLength(1);

    // Move to Trash opens the warning dialog via the shared OwnerEndingProvider (no duplicates).
    setTrashedSpy.mockClear();
    fireEvent.click(screen.getByRole("button", { name: "Trash ticket" }));
    const dialogs = await screen.findAllByRole("dialog");
    expect(dialogs).toHaveLength(1);
    const dialog = dialogs[0]!;
    expect(within(dialog).getByText("Move T-UB412 to Trash?")).toBeTruthy();
    expect(within(dialog).getByText("Fix sign-in cache")).toBeTruthy();
    expect(within(dialog).getByText("1 terminal is running")).toBeTruthy();
    expect(
      within(dialog).getByText("This will stop vitest for this ticket."),
    ).toBeTruthy();

    fireEvent.click(
      within(dialog).getByRole("button", { name: "Move to Trash" }),
    );
    await waitFor(() => {
      expect(setTrashedSpy).toHaveBeenCalledWith("T-UB412", true);
    });
    expect(fake.closedOwners).toEqual([ticketOwner]);
    expect(fake.closedBrowserOwners).toEqual([ticketOwner]);
    expect(savedTerminalTabs(ticketOwner)).toEqual([]);
  });

  it("protects Chat Archive and Trash through useChatActions", async () => {
    const chatOwner: MainObjectOwner = { kind: "chat", id: "c-chat-1" };
    const fake = createFakeSessionClient([
      makeRunningTerminal(chatOwner, "pty-c1", "npm run dev"),
    ]);
    const chatClient = createMockChatClient();
    const archiveSpy = vi
      .spyOn(chatClient, "archive")
      .mockResolvedValue(undefined);
    const trashSpy = vi.spyOn(chatClient, "trash").mockResolvedValue(undefined);

    function ChatActionsHarness() {
      const ref = useRef<HTMLButtonElement>(null);
      const actions = useChatActions({
        chat: {
          id: "c-chat-1",
          title: "Investigate flaky test",
          retention: "active",
          muted: false,
          unseen: false,
        },
        onResult: () => {},
        returnFocus: ref,
      });
      return (
        <>
          <button ref={ref} type="button" onClick={actions.archive}>
            Archive
          </button>
          <button type="button" onClick={actions.trash}>
            Trash
          </button>
          {actions.dialog}
        </>
      );
    }

    render(
      <StatusLineContext value={statusLine}>
        <ChatClientContext value={chatClient}>
          <OwnerEndingProvider client={fake.sessionClient}>
            <ChatActionsHarness />
          </OwnerEndingProvider>
        </ChatClientContext>
      </StatusLineContext>,
    );

    // Archive -> Cancel
    fireEvent.click(screen.getByRole("button", { name: "Archive" }));
    const archiveDialog = await screen.findByRole("dialog");
    expect(within(archiveDialog).getByText("Archive this Chat?")).toBeTruthy();
    fireEvent.click(
      within(archiveDialog).getByRole("button", { name: "Cancel" }),
    );
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
    expect(archiveSpy).not.toHaveBeenCalled();

    // Trash -> Confirm
    fireEvent.click(screen.getByRole("button", { name: "Trash" }));
    const trashDialog = await screen.findByRole("dialog");
    expect(
      within(trashDialog).getByText("Move this Chat to Trash?"),
    ).toBeTruthy();
    fireEvent.click(
      within(trashDialog).getByRole("button", { name: "Move to Trash" }),
    );
    await waitFor(() => {
      expect(trashSpy).toHaveBeenCalledWith("c-chat-1");
    });
    expect(fake.closedOwners).toEqual([chatOwner]);
  });

  it("protects Plan Archive via usePlanArchive", async () => {
    const planOwner: MainObjectOwner = { kind: "plan", id: "plan-42" };
    const fake = createFakeSessionClient([
      makeRunningTerminal(planOwner, "pty-p1", "cargo build"),
    ]);
    const changeSpy = vi
      .spyOn(plansClient, "change")
      .mockResolvedValue(undefined);

    const plan: Plan = {
      id: "plan-42",
      name: "Tabs rollout",
      archived: false,
      purpose: "",
    };
    const fakeState = {
      apply: vi.fn(async (change: () => Promise<unknown>) => {
        await change();
      }),
    } as unknown as PlanViewState;

    function PlanArchiveHarness() {
      const { archive, dialog } = usePlanArchive(plan, fakeState);
      return (
        <>
          <button type="button" onClick={archive}>
            Archive Plan
          </button>
          {dialog}
        </>
      );
    }

    render(
      <StatusLineContext value={statusLine}>
        <OwnerEndingProvider client={fake.sessionClient}>
          <PlanArchiveHarness />
        </OwnerEndingProvider>
      </StatusLineContext>,
    );

    fireEvent.click(screen.getByRole("button", { name: "Archive Plan" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Archive this Plan?")).toBeTruthy();
    expect(within(dialog).getByText("Tabs rollout")).toBeTruthy();
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Archive Plan" }),
    );

    await waitFor(() => {
      expect(changeSpy).toHaveBeenCalledWith("plan-42", null, true);
    });
    expect(fake.closedOwners).toEqual([planOwner]);
    expect(fake.closedBrowserOwners).toEqual([planOwner]);
  });
});
