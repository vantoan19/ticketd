// @vitest-environment jsdom
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import type { ReactNode } from "react";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { TestReads } from "@/lib/workspace-reads/testing";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { AttachmentActionRows } from "@/features/attachments/AttachmentActionRows";
import { LinkChipRows } from "@/features/chats/chat-menus";
import { ChatActionRows } from "@/features/chats/ChatActionsMenu";
import type { ChatActions } from "@/features/chats/use-chat-actions";
import { DocumentActionRows } from "@/features/documents/DocumentActionRows";
import { PlanActionRows } from "@/features/plans/PlanActionRows";
import { PlanRowMenu } from "@/features/plans/PlanRowMenu";
import { ProjectActionRows } from "@/features/projects/ProjectActionRows";
import { ProjectSidebarMenu } from "@/features/projects/ProjectSidebarMenu";
import type { Project } from "@/lib/api/client";
import { planReviewsClient } from "@/lib/api/plan-reviews";
import { SettingsNavigation } from "@/lib/settings-navigation";

beforeAll(async () => {
  await preloadAllLazyViews();
});

afterEach(cleanup);

const noop = () => undefined;

/** The labels of a menu's rows, in order, with their keys. */
function rowsOf(menu: HTMLElement) {
  return within(menu)
    .getAllByRole("menuitem")
    .map((item) => item.textContent);
}

/** Renders `rows` in the ⋯ dropdown and in the right-click menu; both must list the same rows. */
function bothMenus(rows: ReactNode) {
  const dropdown = render(
    <DropdownMenu open>
      <DropdownMenuTrigger>more</DropdownMenuTrigger>
      <DropdownMenuContent>{rows}</DropdownMenuContent>
    </DropdownMenu>,
  );
  const fromDropdown = rowsOf(screen.getByRole("menu"));
  dropdown.unmount();
  render(
    <ContextMenuTarget label="Record actions" menu={() => rows}>
      <button type="button">record</button>
    </ContextMenuTarget>,
  );
  fireEvent.contextMenu(screen.getByRole("button", { name: "record" }));
  const fromContext = rowsOf(
    screen.getByRole("menu", { name: "Record actions" }),
  );
  return { fromDropdown, fromContext };
}

const chat = (over: Partial<ChatActions["chat"]> = {}): ChatActions => ({
  chat: {
    id: "c1",
    title: "Limiter",
    retention: "active",
    muted: false,
    pinned: false,
    unseen: true,
    ...over,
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
});

describe("shared action parity: the ⋯ menu and the right-click menu list the same rows", () => {
  it("Chats", () => {
    const { fromDropdown, fromContext } = bothMenus(
      <ChatActionRows actions={chat()} onOpen={noop} />,
    );
    expect(fromContext).toEqual([
      "Open↵",
      "Mark as read",
      "Mute notifications",
      "Pin Chat",
      "Rename…",
      "Link a record…",
      "Archive",
      "Move to Trash",
    ]);
    expect(fromDropdown).toEqual(fromContext);
  });

  it("Chats swap toggle labels", () => {
    const { fromContext } = bothMenus(
      <ChatActionRows
        actions={chat({ unseen: false, muted: true, pinned: true })}
      />,
    );
    expect(fromContext).toEqual([
      "Mark as unread",
      "Unmute notifications",
      "Unpin Chat",
      "Rename…",
      "Link a record…",
      "Archive",
      "Move to Trash",
    ]);
  });

  it("Documents", () => {
    const { fromDropdown, fromContext } = bothMenus(
      <DocumentActionRows
        actions={{
          onOpen: noop,
          onOpenGraph: noop,
          onHistory: noop,
          pin: { pinned: false, toggle: noop },
          onCreateTicket: noop,
          onCopyLink: noop,
          onExport: noop,
          trash: { trashed: false, toggle: noop },
        }}
      />,
    );
    expect(fromContext).toEqual([
      "Open↵",
      "Open in graph",
      "History…",
      "Pin DocumentP",
      "Create ticket from this",
      "Copy Markdown link",
      "Export Markdown with files…",
      "Move to Trash",
    ]);
    expect(fromDropdown).toEqual(fromContext);
  });

  it("Plans", () => {
    const { fromDropdown, fromContext } = bothMenus(
      <PlanActionRows
        actions={{
          onOpen: noop,
          onOpenGraph: noop,
          rename: { run: noop },
          linkDocument: { run: noop },
          startChat: { run: noop },
          archive: { archived: false, run: noop },
        }}
      />,
    );
    expect(fromContext).toEqual([
      "Open↵",
      "Open in graph",
      "Rename",
      "Link a Document…",
      "Start chat",
      "Archive Plan",
    ]);
    expect(fromDropdown).toEqual(fromContext);
  });

  it("Projects", () => {
    const { fromDropdown, fromContext } = bothMenus(
      <ProjectActionRows
        actions={{
          open: { run: noop, key: true },
          showInFinder: { run: noop },
          newTicket: { run: noop },
          newChat: noop,
          edit: noop,
          instructions: noop,
          copyId: noop,
          archive: { archived: false, run: noop },
        }}
      />,
    );
    expect(fromContext).toEqual([
      "Open↵",
      expect.stringMatching(/^Show in /),
      "New ticket",
      "New Chat",
      "Edit project…",
      "Project instructions…",
      "Copy project ID",
      "Archive project",
    ]);
    expect(fromDropdown).toEqual(fromContext);
  });

  it("ticket files and unused files", () => {
    const ticketFile = bothMenus(
      <AttachmentActionRows
        actions={{
          onOpen: noop,
          rename: noop,
          replace: noop,
          copyLink: noop,
          exportFile: { run: noop },
          detach: { run: noop },
        }}
      />,
    );
    expect(ticketFile.fromContext).toEqual([
      "Open↵",
      "Rename…",
      "Replace…",
      "Copy link",
      "Export file",
      "Detach from ticket",
    ]);
    expect(ticketFile.fromDropdown).toEqual(ticketFile.fromContext);
    cleanup();
    const unused = bothMenus(
      <AttachmentActionRows
        actions={{
          onOpen: noop,
          rename: noop,
          restore: noop,
          purge: { run: noop, pending: false },
        }}
      />,
    );
    expect(unused.fromContext).toEqual([
      "Open↵",
      "Rename…",
      "Restore",
      "Delete permanently…",
    ]);
    expect(unused.fromDropdown).toEqual(unused.fromContext);
  });

  it("only destructive rows are red, and Reactivate is not", () => {
    render(
      <ContextMenuTarget
        label="Plan actions"
        menu={() => (
          <PlanActionRows
            actions={{ archive: { archived: true, run: noop } }}
          />
        )}
      >
        <button type="button">plan</button>
      </ContextMenuTarget>,
    );
    fireEvent.contextMenu(screen.getByRole("button", { name: "plan" }));
    const row = screen.getByRole("menuitem", { name: "Reactivate" });
    expect(row.getAttribute("data-variant")).not.toBe("destructive");
  });

  it("omits single-row middle groups across partial Document, Project, File and Chat chip menus", () => {
    const check = (rows: ReactNode, expectedSeparators: number) => {
      render(
        <ContextMenuTarget label="Test actions" menu={() => rows}>
          <button type="button">target</button>
        </ContextMenuTarget>,
      );
      fireEvent.contextMenu(screen.getByRole("button", { name: "target" }));
      const menu = screen.getByRole("menu", { name: "Test actions" });
      expect(within(menu).queryAllByRole("separator")).toHaveLength(
        expectedSeparators,
      );
      cleanup();
    };
    check(
      <ProjectActionRows
        actions={{
          open: { run: noop, key: true },
          showInFinder: { run: noop },
          copyId: noop,
          archive: { archived: true, run: noop },
        }}
      />,
      1,
    );
    check(
      <DocumentActionRows
        actions={{
          onOpenGraph: noop,
          onHistory: noop,
          onCreateTicket: noop,
          onCopyLink: noop,
          onExport: noop,
          trash: { trashed: false, toggle: noop },
        }}
      />,
      2,
    );
    check(
      <AttachmentActionRows
        actions={{
          onOpen: noop,
          rename: noop,
          copyLink: noop,
          removeRemote: noop,
        }}
      />,
      2,
    );
    check(
      <LinkChipRows
        openLabel="Open beside Chat"
        reference={undefined}
        markdown="[Doc](ticketd://document/d1)"
        actions={{ copy: vi.fn(), reveal: vi.fn() }}
        onOpen={noop}
        onOpenInAll={undefined}
        onRemove={noop}
      />,
      1,
    );
  });
});

describe("right-click and Shift+F10", () => {
  it("opens a card's menu from its inner button without activating it", () => {
    const open = vi.fn();
    const select = vi.fn();
    render(
      <ContextMenuTarget
        label="Plan actions"
        ring="card"
        menu={() => (
          <PlanActionRows
            actions={{
              onOpen: select,
              archive: { archived: false, run: noop },
            }}
          />
        )}
      >
        <li>
          <button type="button" onClick={open}>
            Open plan
          </button>
        </li>
      </ContextMenuTarget>,
      { container: document.body.appendChild(document.createElement("ul")) },
    );
    const inner = screen.getByRole("button", { name: "Open plan" });
    inner.focus();
    fireEvent.keyDown(inner, { key: "F10", shiftKey: true });
    expect(screen.getByRole("menu", { name: "Plan actions" })).toBeTruthy();
    expect(open).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("menuitem", { name: /^Open/ }));
    expect(select).toHaveBeenCalledOnce();
  });

  it("opens a sidebar Project's menu by right-click and Shift+F10", () => {
    const project = {
      id: "p1",
      name: "Ticketd",
      path: "/work/ticketd",
      paths: ["/work/ticketd"],
    } as Project;
    const onOpen = vi.fn();
    render(
      <ProjectSidebarMenu
        project={project}
        active={false}
        onOpen={onOpen}
        onChange={async () => {}}
      >
        <button type="button">Ticketd</button>
      </ProjectSidebarMenu>,
    );
    const item = screen.getByRole("button", { name: "Ticketd" });
    fireEvent.contextMenu(item);
    expect(rowsOf(screen.getByRole("menu"))).toEqual([
      "Open↵",
      expect.stringMatching(/^Show in /),
      "New ticket",
      "New Chat",
      "Edit project…",
      "Copy project ID",
      "Archive project",
    ]);
    fireEvent.click(screen.getByRole("menuitem", { name: /^Open/ }));
    expect(onOpen).toHaveBeenCalledOnce();
    cleanup();
    render(
      <ProjectSidebarMenu
        project={project}
        active={false}
        onOpen={onOpen}
        onChange={async () => {}}
      >
        <button type="button">Ticketd</button>
      </ProjectSidebarMenu>,
    );
    const again = screen.getByRole("button", { name: "Ticketd" });
    again.focus();
    fireEvent.keyDown(again, { key: "F10", shiftKey: true });
    expect(screen.getByRole("menu", { name: "Ticketd actions" })).toBeTruthy();
  });

  it("Project instructions… opens Settings › Instructions on that Project", () => {
    const project = {
      id: "p1",
      name: "Ticketd",
      path: "/work/ticketd",
      paths: ["/work/ticketd"],
    } as Project;
    const openSettings = vi.fn();
    render(
      <SettingsNavigation.Provider value={openSettings}>
        <ProjectSidebarMenu
          project={project}
          active={false}
          onOpen={vi.fn()}
          onChange={async () => {}}
        >
          <button type="button">Ticketd</button>
        </ProjectSidebarMenu>
      </SettingsNavigation.Provider>,
    );
    fireEvent.contextMenu(screen.getByRole("button", { name: "Ticketd" }));
    expect(rowsOf(screen.getByRole("menu"))).toEqual([
      "Open↵",
      expect.stringMatching(/^Show in /),
      "New ticket",
      "New Chat",
      "Edit project…",
      "Project instructions…",
      "Copy project ID",
      "Archive project",
    ]);
    fireEvent.click(
      screen.getByRole("menuitem", { name: "Project instructions…" }),
    );
    expect(openSettings).toHaveBeenCalledWith("instructions", {
      projectId: "p1",
    });
  });

  it("a project without a checkout says why Show in Finder is unavailable", () => {
    const project = { id: "p2", name: "Bare", path: "", paths: [] } as Project;
    render(
      <ProjectSidebarMenu
        project={project}
        active={false}
        onOpen={noop}
        onChange={async () => {}}
      >
        <button type="button">Bare</button>
      </ProjectSidebarMenu>,
    );
    fireEvent.contextMenu(screen.getByRole("button", { name: "Bare" }));
    const row = screen.getByRole("menuitem", { name: /Show in/ });
    expect(row.getAttribute("aria-disabled")).toBe("true");
    expect(row.textContent).toContain("No checkout is registered.");
  });

  it("returns focus to the right-clicked Plan card after closing Rename", async () => {
    render(
      <TestReads>
        <ul>
          <PlanRowMenu
            plan={{ id: "p1", name: "Plan Alpha", archived: false }}
            ring="card"
            onOpen={noop}
          >
            <li>
              <button type="button">Plan Alpha</button>
            </li>
          </PlanRowMenu>
        </ul>
      </TestReads>,
    );
    const trigger = screen.getByRole("button", { name: "Plan Alpha" });
    fireEvent.contextMenu(trigger);
    fireEvent.click(screen.getByRole("menuitem", { name: "Rename" }));
    const dialog = await screen.findByRole("dialog", { name: "Rename Plan" });
    expect(within(dialog).getByLabelText("Plan name")).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "Rename Plan" })).toBeNull(),
    );
    expect(document.activeElement).toBe(trigger);
  });
});

describe("How you review", () => {
  it("is in a Plan's right-click menu and opens the choice", async () => {
    vi.spyOn(planReviewsClient, "show").mockResolvedValue({
      plan_id: "p1",
      once: false,
      agent: null,
      can_choose: true,
      open: [],
      done: 0,
      report: null,
      accepted: null,
      changed: null,
      request: null,
      writing: null,
      starts_here: false,
    });
    render(
      <TestReads>
        <ul>
          <PlanRowMenu
            plan={{ id: "p1", name: "Plan Alpha", archived: false }}
            ring="card"
            onOpen={noop}
          >
            <li>
              <button type="button">Plan Alpha</button>
            </li>
          </PlanRowMenu>
        </ul>
      </TestReads>,
    );
    fireEvent.contextMenu(screen.getByRole("button", { name: "Plan Alpha" }));
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "How you review…" }),
    );

    expect(
      await screen.findByRole("dialog", {
        name: "How do you want to review this Plan?",
      }),
    ).toBeTruthy();
  });
});
