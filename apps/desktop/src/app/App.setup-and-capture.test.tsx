// @vitest-environment jsdom
import { vi } from "vitest";

vi.mock(
  "@/lib/feature-availability",
  async () => (await import("./app-test-mocks")).graphAvailability,
);
vi.mock(
  "@tauri-apps/api/core",
  async () => (await import("./app-test-mocks")).tauriCoreMock,
);
vi.mock("@/lib/sync-api", async (original) => ({
  ...(await original<typeof import("@/lib/sync-api")>()),
  onSyncStatus: (await import("./app-test-mocks")).onSyncStatusMock,
}));
vi.mock("@/features/tickets/DependencyGraph", () => ({ default: () => null }));
vi.mock(
  "@/components/layout/launch",
  async () => (await import("./app-test-mocks")).launchMock,
);
vi.mock(
  "@uiw/react-codemirror",
  async () => (await import("./app-test-mocks")).codeMirrorMock,
);

import { DraftRecoveryProvider } from "@/lib/draft-recovery";
import {
  reportWorkspaceFailure,
  clearWorkspaceFailure,
} from "@/lib/workspace-state";
import {
  act,
  fireEvent,
  render,
  waitFor,
  screen,
  within,
} from "@testing-library/react";
import { expect, test } from "vitest";
import userEvent from "@testing-library/user-event";
import { App } from "@/app/App";
import {
  attachmentBrowseFixture,
  bridgeDefault,
  mockFileViewReads,
  registeredFileAvailability,
} from "@/test/bridge-defaults";
import { syncStatus, syncSettings } from "@/features/sync/sync-fixtures";
import {
  bridge,
  bulkTicket,
  counted,
  dialogAnimationSignals,
  graphAvailability,
  openMenu,
  openNewTicket,
  paletteTickets,
  renderBulk,
  setupAppTestLifecycle,
  openFiles,
} from "./app-test-harness";
import { watchPlanHeaderWidth } from "@/test/narrow-plan-header";

setupAppTestLifecycle();

test("first run creates through the shared dialog and gives way to the ticket list", async () => {
  let created = false;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "find_tickets") return created ? [bulkTicket(1)] : [];
      if (command === "create_ticket") {
        created = true;
        return bulkTicket(1);
      }
      if (command === "show_ticket") return bulkTicket(1);
      if (command === "workspace_info")
        return {
          ...((await bridgeDefault(command)) as object),
          tickets: created ? 1 : 0,
        };
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  const guide = await screen.findByRole("region", {
    name: "Your workspace is ready",
  });
  fireEvent.click(within(guide).getByRole("button", { name: /New ticket/ }));
  fireEvent.change(await screen.findByRole("textbox", { name: "Title" }), {
    target: { value: "First" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await screen.findByRole("button", { name: /First/ });
  expect(
    screen.queryByRole("region", { name: "Your workspace is ready" }),
  ).toBeNull();
});

test("first-run Set up ticketd settles successful reads and keeps Settings navigation responsive", async () => {
  let reads = 0;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      // Stop a regressed effect loop at the bridge boundary, rather than hanging
      // the runner. Every answer before the cap is a valid successful read.
      if (command === "agent_skills") {
        if (++reads > 8) throw new Error("Agent skill checks did not settle");
        return [];
      }
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  const guide = await screen.findByRole("region", {
    name: "Your workspace is ready",
  });
  fireEvent.click(
    within(guide).getByRole("button", { name: "Set up ticketd" }),
  );
  expect(
    await screen.findByRole("heading", { level: 1, name: "Set up ticketd" }),
  ).toBeTruthy();
  expect(await screen.findByText("Agents can use ticketd")).toBeTruthy();
  expect(reads).toBeLessThanOrEqual(6);
  fireEvent.click(screen.getByRole("button", { name: "Appearance" }));
  expect(
    screen.getByRole("heading", { level: 1, name: "Appearance" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /Back to All tickets/ }));
  expect(
    await screen.findByRole("region", { name: "Your workspace is ready" }),
  ).toBeTruthy();
});

test("Settings Agent skills settles reads and refreshes its setup dot after install and Check again", async () => {
  let reads = 0;
  let installed = false;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "agent_skills") {
        if (++reads > 12) throw new Error("Agent skill checks did not settle");
        return [
          {
            id: "claude",
            name: "Claude Code",
            path: "/fake/skills",
            detected: true,
            state: installed ? "installed" : "not_installed",
            error: null,
          },
        ];
      }
      if (command === "install_agent_skill") {
        installed = true;
        return { backup: null };
      }
      if (command === "check_cli") {
        return {
          ...(bridgeDefault(command, args) as object),
          found: true,
          on_path: true,
          version: "0.1.0",
          version_matches: true,
          workspace_matches: true,
        };
      }
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await act(async () => {});
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  const nav = within(
    await screen.findByRole("navigation", { name: "Settings sections" }),
  );
  fireEvent.click(nav.getByRole("button", { name: /^Agent skills/ }));
  await screen.findByRole("button", { name: "Install for Claude Code" });
  expect(reads).toBeLessThanOrEqual(6);
  const skillNav = () =>
    within(nav.getByRole("button", { name: /^Agent skills/ }));
  expect(skillNav().getByRole("img", { name: "Needs setup" })).toBeTruthy();

  fireEvent.click(
    screen.getByRole("button", { name: "Install for Claude Code" }),
  );
  await act(async () => {});
  expect(screen.getByText("Done for Claude Code.")).toBeTruthy();
  expect(skillNav().queryByRole("img", { name: "Needs setup" })).toBeNull();
  expect(
    bridge.invoke.mock.calls.filter(
      ([command]) => command === "install_agent_skill",
    ),
  ).toEqual([["install_agent_skill", { agent: "claude", replace: false }]]);

  installed = false;
  fireEvent.click(screen.getByRole("button", { name: "Check again" }));
  await act(async () => {});
  expect(
    screen.getByRole("button", { name: "Install for Claude Code" }),
  ).toBeTruthy();
  expect(skillNav().getByRole("img", { name: "Needs setup" })).toBeTruthy();
  expect(reads).toBeLessThanOrEqual(10);
  fireEvent.click(nav.getByRole("button", { name: "Appearance" }));
  expect(
    screen.getByRole("heading", { level: 1, name: "Appearance" }),
  ).toBeTruthy();
});

test("Agent skills keeps installed rows and local recovery through a failed refresh", async () => {
  const user = userEvent.setup();
  let fail = false;
  let reads = 0;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "agent_skills") {
        if (++reads > 12) throw new Error("Agent skill checks did not settle");
        if (fail) throw new Error("Synthetic cached refresh failure");
        return [
          {
            id: "codex",
            name: "Codex",
            path: "/fake/skills",
            detected: true,
            state: "installed",
            error: null,
          },
        ];
      }
      if (command === "check_cli") {
        return {
          ...(bridgeDefault(command, args) as object),
          found: true,
          on_path: true,
          version: "0.1.0",
          version_matches: true,
          workspace_matches: true,
        };
      }
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Settings" }));
  const nav = within(
    screen.getByRole("navigation", { name: "Settings sections" }),
  );
  await user.click(nav.getByRole("button", { name: /^Agent skills/ }));
  const skill = await screen.findByRole("region", { name: "Skill status" });
  const agents = screen.getByRole("region", {
    name: "Chat apps on this computer",
  });
  await within(skill).findByText("Installed");
  const codex = within(agents).getByRole("listitem");
  const check = within(skill).getByRole("button", { name: "Check again" });
  const settled = reads;
  fail = true;
  await user.click(check);
  const failure = await within(skill).findByRole("alert");
  expect(within(failure).getByText("Refresh failed")).toBeTruthy();
  expect(within(skill).getByText("Installed")).toBeTruthy();
  expect(within(agents).getByRole("listitem")).toBe(codex);
  expect(within(codex).getByText("Installed")).toBeTruthy();
  expect(reads).toBe(settled + 1);
  const details = within(failure).getByRole("button", { name: "Details" });
  await user.click(details);
  const popup = await screen.findByRole("dialog", { name: "Failure details" });
  expect(
    within(popup).getByText(/Synthetic cached refresh failure/),
  ).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("dialog", { name: "Failure details" })).toBeNull();
  expect(document.activeElement).toBe(details);
  expect(within(skill).getByRole("button", { name: "Check again" })).toBe(
    check,
  );
  fail = false;
  await user.click(within(failure).getByRole("button", { name: "Retry" }));
  await vi.waitFor(() => expect(within(skill).queryByRole("alert")).toBeNull());
  expect(within(skill).getByText("Installed")).toBeTruthy();
  expect(within(agents).getByRole("listitem")).toBe(codex);
  expect(reads).toBeLessThanOrEqual(settled + 3);
  expect(
    within(nav.getByRole("button", { name: /^Agent skills/ })).queryByRole(
      "img",
      { name: "Needs setup" },
    ),
  ).toBeNull();
});

test("Settings Command line settles successful checks and Check again updates the setup dot", async () => {
  let reads = 0;
  let installed = false;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "check_cli") {
        if (++reads > 12) throw new Error("Command-line checks did not settle");
        return installed
          ? {
              found: true,
              on_path: true,
              path: "/fake/bin/ticketd",
              version: "0.1.0",
              version_matches: true,
              workspace_path: "/fake/workspace.sqlite3",
              workspace_matches: true,
              app_version: "0.1.0",
              app_workspace_path: "/fake/workspace.sqlite3",
              suggested_directory: "~/.local/bin",
            }
          : bridgeDefault(command, args);
      }
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await act(async () => {});
  fireEvent.click(screen.getByRole("button", { name: "Settings" }));
  const nav = within(
    await screen.findByRole("navigation", { name: "Settings sections" }),
  );
  fireEvent.click(nav.getByRole("button", { name: /^Command line/ }));
  await act(async () => {});
  expect(reads).toBeLessThanOrEqual(5);
  expect(await screen.findByText("Not installed")).toBeTruthy();
  const cliNav = () =>
    within(nav.getByRole("button", { name: /^Command line/ }));
  expect(cliNav().getByRole("img", { name: "Needs setup" })).toBeTruthy();

  installed = true;
  fireEvent.click(screen.getByRole("button", { name: "Check again" }));
  await act(async () => {});
  expect(
    await screen.findByText("Matches this app and uses this Workspace."),
  ).toBeTruthy();
  expect(cliNav().queryByRole("img", { name: "Needs setup" })).toBeNull();
  installed = false;
  fireEvent.click(screen.getByRole("button", { name: "Check again" }));
  await act(async () => {});
  expect(await screen.findByText("Not installed")).toBeTruthy();
  expect(cliNav().getByRole("img", { name: "Needs setup" })).toBeTruthy();
  expect(reads).toBeLessThanOrEqual(9);
  fireEvent.click(nav.getByRole("button", { name: "Appearance" }));
  expect(
    screen.getByRole("heading", { level: 1, name: "Appearance" }),
  ).toBeTruthy();
});

test("first run reads completed steps and opens the exact existing Settings sections", async () => {
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      // The agents step needs the command as well as the skill.
      if (command === "check_cli")
        return {
          ...((await bridgeDefault(command)) as object),
          found: true,
          on_path: true,
          path: "/usr/local/bin/ticketd",
          version: "0.1.0",
          version_matches: true,
          workspace_matches: true,
        };
      if (command === "agent_skills")
        return [
          {
            id: "claude",
            name: "Claude Code",
            path: "/fake/skills",
            detected: true,
            state: "installed",
            error: null,
          },
        ];
      if (command === "sync_status")
        return syncStatus({ connection: "connected" });
      if (command === "sync_settings") return syncSettings();
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  const guide = await screen.findByRole("region", {
    name: "Your workspace is ready",
  });
  expect(await within(guide).findByText(/Work with your agents/)).toBeTruthy();
  await act(async () => {});
  expect(
    within(guide)
      .getByText(/Work with your agents/)
      .closest('[data-slot="step"]')
      ?.getAttribute("data-state"),
  ).toBe("done");
  expect(
    within(guide)
      .getByText(/Sync across computers/)
      .closest('[data-slot="step"]')
      ?.getAttribute("data-state"),
  ).toBe("done");
  fireEvent.click(
    within(guide).getByRole("button", { name: "Set up ticketd" }),
  );
  expect(
    await screen.findByRole("heading", { level: 1, name: "Set up ticketd" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: /Back to All tickets/ }));
  fireEvent.click(
    within(
      await screen.findByRole("region", { name: "Your workspace is ready" }),
    ).getByRole("button", { name: "Workspace sync" }),
  );
  expect(
    await screen.findByRole("heading", { level: 1, name: "Workspace sync" }),
  ).toBeTruthy();
  expect(
    bridge.invoke.mock.calls.some(([command]) =>
      ["install_agent_skill", "sync_connect", "sync_setup"].includes(command),
    ),
  ).toBe(false);
});

test.each(["ready", "trashed"] as const)(
  "first run stays absent when existing tickets are %s",
  async (kind) => {
    bridge.invoke.mockImplementation(
      async (command: string, args?: Record<string, unknown>) => {
        if (command === "workspace_info")
          return {
            ...((await bridgeDefault(command)) as object),
            tickets: kind === "ready" ? 1 : 0,
          };
        if (command === "list_trash")
          return [{ ...bulkTicket(1), trashed: true }];
        if (command === "find_tickets") return [];
        return bridgeDefault(command, args);
      },
    );
    render(<App />);
    await act(async () => {});
    expect(await screen.findByText("No tickets yet")).toBeTruthy();
    if (kind === "ready") {
      fireEvent.keyDown(document.body, { key: "g" });
      fireEvent.keyDown(document.body, { key: "r" });
    } else {
      fireEvent.click(screen.getByRole("button", { name: "Trash" }));
    }
    expect(
      await screen.findByText(kind === "ready" ? "No Ready tickets" : "First"),
    ).toBeTruthy();
    expect(
      screen.queryByRole("region", { name: "Your workspace is ready" }),
    ).toBeNull();
    expect(screen.queryByRole("button", { name: "Set up ticketd" })).toBeNull();
  },
);

test("the ticket actions Reminder and H open the same choices", async () => {
  paletteTickets();
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /Open Ticket/ }));
  const actions = await screen.findByRole("button", { name: "Ticket actions" });
  fireEvent.keyDown(actions, { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: "Remind me…" }));
  expect(await screen.findByText("Reminder of T-KQ1")).toBeTruthy();
  const palette = screen.getByRole("combobox", {
    name: "Search tickets and destinations",
  });
  fireEvent.keyDown(palette, { key: "Escape" });
  await vi.waitFor(() => expect(document.activeElement).toBe(actions));
  fireEvent.keyDown(actions, { key: "h" });
  expect(await screen.findByText("Reminder of T-KQ1")).toBeTruthy();
});

test("menu Follow keeps failures in the pane status line, retries and respects read-only state", async () => {
  const current = bulkTicket(1, { title: "Follow outcome" });
  let following = false;
  let failed = true;
  bridge.invoke.mockImplementation(
    (command: string, args?: { following?: boolean }) => {
      if (command === "find_tickets") return [current];
      if (command === "show_ticket") return current;
      if (command === "is_following") return following;
      if (command === "set_following") {
        if (failed) throw new Error("Storage is busy");
        following = args?.following ?? false;
        return null;
      }
      return bridgeDefault(command);
    },
  );
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: /Follow outcome/ }),
  );
  // Follow is a toggle that swaps its label (Follow, Unfollow), not a check.
  async function openFollow(following: boolean) {
    const actions = await screen.findByRole("button", {
      name: "Ticket actions",
    });
    fireEvent.keyDown(actions, { key: "Enter" });
    return screen.findByRole("menuitem", {
      name: following ? "Unfollow" : "Follow",
    });
  }
  fireEvent.click(await openFollow(false));
  const retry = await screen.findByRole("button", { name: "Retry" });
  expect(
    within(screen.getByRole("region", { name: "T-KQ1" })).queryByRole(
      "button",
      { name: "Follow" },
    ),
  ).toBeNull();
  failed = false;
  fireEvent.click(retry);
  expect(await openFollow(true)).toBeTruthy();
  following = false;
  const unfollowed = await screen.findByRole(
    "menuitem",
    { name: "Follow" },
    { timeout: 3000 },
  );
  act(() => reportWorkspaceFailure("workspace_read_only", "Read only"));
  expect(unfollowed.getAttribute("aria-disabled")).toBe("true");
});

test("New ticket expands without replacing the rich draft and creates once from a focused property", async () => {
  await import("@/features/markdown/MarkdownEditor");
  vi.useFakeTimers();
  const created = bulkTicket(16, { title: "Keep every keystroke" });
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "create_ticket") return created;
    return bridgeDefault(command);
  });
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  await openNewTicket();
  const title = screen.getByRole("textbox", { name: "Title" });
  expect(document.activeElement).toBe(title);
  fireEvent.change(title, { target: { value: "Keep every keystroke" } });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(
    screen.getByRole("textbox", { name: "Description rich text" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  fireEvent.change(
    screen.getByRole("textbox", { name: "Description source" }),
    {
      target: {
        value:
          "# Exact draft\n\n- [ ] Keep **this**\n\n```mermaid\ngraph LR; A-->B\n```",
      },
    },
  );
  fireEvent.click(screen.getByRole("button", { name: "Use rich editor" }));
  const beforeExpand = screen.getByRole("textbox", {
    name: "Description rich text",
  });
  fireEvent.click(
    within(screen.getByRole("dialog", { name: "New ticket" }))
      .getAllByRole("button", { name: "Expand" })
      .at(-1)!,
  );
  expect(screen.getByRole("textbox", { name: "Description rich text" })).toBe(
    beforeExpand,
  );
  fireEvent.click(screen.getByRole("switch", { name: "Create more" }));
  const status = screen.getByRole("button", { name: "Status: Todo" });
  status.focus();
  fireEvent.keyDown(status, { key: "Enter", ctrlKey: true });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "create_ticket",
  );
  expect(writes).toHaveLength(1);
  expect(writes[0]?.[1]).toMatchObject({
    title: "Keep every keystroke",
    body: expect.stringContaining("A-->B"),
  });
  expect(screen.queryByRole("listbox", { name: "Status choices" })).toBeNull();
  expect(screen.getByText("Created T-KQ16.")).toBeTruthy();
  expect(document.activeElement).toBe(
    screen.getByRole("textbox", { name: "Title" }),
  );
});

test("Capture saves a linked Document without changing the thought and keeps it in Documents", async () => {
  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({ documentsView: "recent" }),
  );
  await import("@/features/markdown/MarkdownEditor");
  vi.useFakeTimers();
  const ticket = bulkTicket(1);
  let documentBody: string | null = null;
  bridge.invoke.mockImplementation(
    async (command: string, args?: { body?: string }) => {
      if (command === "find_tickets") return [ticket];
      if (command === "show_ticket") return ticket;
      if (command === "save_document") {
        documentBody = args?.body ?? "";
        return {
          id: "capture-1",
          title: "Drag idea",
          body: documentBody,
          created_at: "2026-11-16",
          updated_at: "2026-11-16",
          trashed: false,
        };
      }
      if (command === "recent_documents" && documentBody !== null)
        return [{ id: "capture-1", heading: "Drag idea" }];
      if (command === "document_version") return ["2026-11-16", false];
      return bridgeDefault(command);
    },
  );
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.keyDown(window, { key: "N", ctrlKey: true, shiftKey: true });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const card = within(screen.getByRole("dialog", { name: "New Document" }));
  expect(card.getByText("Linked to")).toBeTruthy();
  expect(card.getByText("T-KQ1")).toBeTruthy();
  expect(card.getByText("Kept in Documents")).toBeTruthy();
  fireEvent.change(card.getByRole("textbox", { name: "Title" }), {
    target: { value: "Drag idea" },
  });
  fireEvent.click(card.getByRole("button", { name: "Edit Markdown source" }));
  fireEvent.change(card.getByRole("textbox", { name: "Your thought source" }), {
    target: { value: "Reserve column height." },
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(400);
  });
  expect(documentBody).toBe(
    "Reserve column height.\n\n[T-KQ1](ticketd://ticket/T-KQ1)",
  );
  expect(
    card.getByRole("textbox", { name: "Your thought source" }),
  ).toHaveProperty("value", "Reserve column height.");
  expect(card.getByText("Saved")).toBeTruthy();
  fireEvent.click(card.getByRole("button", { name: "Close" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Documents" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(
    screen.getAllByRole("button", { name: /Drag idea/ }).length,
  ).toBeGreaterThan(0);
});

test("read-only Capture keeps an exact text draft across restart and retries the original save", async () => {
  await import("@/features/markdown/MarkdownEditor");
  vi.useFakeTimers();
  let writable = false;
  bridge.invoke.mockImplementation(
    async (
      command: string,
      args?: { draft?: { revision: number }; body?: string },
    ) => {
      if (command === "draft_retentions") return [];
      if (command === "draft_cutover_pending") return false;
      if (command === "retain_draft") {
        if (!writable)
          throw { code: "workspace_read_only", message: "read-only" };
        return { ...args?.draft, revision: (args?.draft?.revision ?? 0) + 1 };
      }
      if (command === "save_document")
        return {
          id: "recovered-capture",
          title: null,
          body: args?.body ?? "",
          created_at: "2026-11-16",
          updated_at: "2026-11-16",
          trashed: false,
        };
      if (command === "document_version") return ["2026-11-16", false];
      return bridgeDefault(command);
    },
  );
  const first = render(
    <DraftRecoveryProvider>
      <App />
    </DraftRecoveryProvider>,
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.keyDown(window, { key: "N", ctrlKey: true, shiftKey: true });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  const exact = "# Retry policy\n\n- [ ] Keep **all** keystrokes\n";
  fireEvent.change(
    screen.getByRole("textbox", { name: "Your thought source" }),
    { target: { value: exact } },
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(400);
  });
  fireEvent.click(screen.getByRole("button", { name: "Close and keep draft" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.queryByRole("dialog", { name: "New Document" })).toBeNull();
  first.unmount();
  clearWorkspaceFailure();
  render(
    <DraftRecoveryProvider>
      <App />
    </DraftRecoveryProvider>,
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.keyDown(window, { key: "N", ctrlKey: true, shiftKey: true });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  expect(
    screen.getByRole("textbox", { name: "Your thought source" }),
  ).toHaveProperty("value", exact);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(400);
  });
  writable = true;
  fireEvent.click(
    within(screen.getByRole("dialog", { name: "New Document" })).getByRole(
      "button",
      { name: "Retry" },
    ),
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText("Saved")).toBeTruthy();
  const saves = bridge.invoke.mock.calls.filter(
    ([command]) => command === "save_document",
  );
  expect(saves).toHaveLength(1);
  expect(saves[0]?.[1]).toMatchObject({ body: exact });
  expect(
    localStorage.getItem("ticketd:capture-text-fallback:workspace-test"),
  ).toBeNull();
});

test("Capture refuses browser-only recovery for canonical attachment references", async () => {
  await import("@/features/markdown/MarkdownEditor");
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "draft_retentions") return [];
    if (command === "draft_cutover_pending") return false;
    if (command === "retain_draft")
      throw { code: "workspace_read_only", message: "read-only" };
    return bridgeDefault(command);
  });
  render(
    <DraftRecoveryProvider>
      <App />
    </DraftRecoveryProvider>,
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.keyDown(window, { key: "N", ctrlKey: true, shiftKey: true });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  const exact =
    "[Trace][file]\n\n[file]: ticketd&#58;//attachment/workspace-test/file-1";
  fireEvent.change(
    screen.getByRole("textbox", { name: "Your thought source" }),
    { target: { value: exact } },
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(400);
  });
  fireEvent.click(screen.getByRole("button", { name: "Close and keep draft" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByRole("dialog", { name: "New Document" })).toBeTruthy();
  expect(
    screen.getByRole("textbox", { name: "Your thought source" }),
  ).toHaveProperty("value", exact);
  expect(
    screen.queryByRole("button", { name: "Close and keep draft" }),
  ).toBeNull();
  expect(
    localStorage.getItem("ticketd:capture-text-fallback:workspace-test"),
  ).toBeNull();
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "save_document"),
  ).toHaveLength(0);
});

test("New ticket blocker search retains its selection and query through failure and Retry", async () => {
  await import("@/features/markdown/MarkdownEditor");
  vi.useFakeTimers();
  const blocker = bulkTicket(1);
  let failed = false;
  bridge.invoke.mockImplementation(async (command: string, args) => {
    if (command === "search_tickets") {
      if (args.query === "missing" && !failed) {
        failed = true;
        throw new Error("Workspace temporarily unavailable");
      }
      return [blocker];
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  await openNewTicket();
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Kept title" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Blocked by: none" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  fireEvent.click(screen.getByRole("option", { name: /T-KQ1.*First/ }));
  const search = screen.getByPlaceholderText("Search blocked by…");
  fireEvent.change(search, { target: { value: "missing" } });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  expect(screen.getByRole("alert")).toHaveProperty(
    "textContent",
    expect.stringContaining("Couldn't search tickets"),
  );
  expect(search).toHaveProperty("value", "missing");
  expect(
    screen
      .getByRole("option", { name: /T-KQ1.*Selected blocker/ })
      .getAttribute("aria-checked"),
  ).toBe("true");
  expect(screen.queryByText("No matches")).toBeNull();
  expect(
    screen.getByRole("button", { name: "Blocked by: T-KQ1" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Details" }));
  expect(screen.getByText(/Workspace temporarily unavailable/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  expect(search).toHaveProperty("value", "missing");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(
    screen
      .getByRole("option", { name: /T-KQ1.*First/ })
      .getAttribute("aria-checked"),
  ).toBe("true");
  fireEvent.keyDown(search, { key: "Escape" });
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Kept title",
  );
  expect(
    bridge.invoke.mock.calls.filter(([command]) => command === "create_ticket"),
  ).toHaveLength(0);
});

test("New ticket keeps its draft and retries creation with all blockers atomically", async () => {
  await import("@/features/markdown/MarkdownEditor");
  vi.useFakeTimers();
  const blocker = bulkTicket(1);
  const created = bulkTicket(2, { title: "Dependent" });
  let failCreate = true;
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "search_tickets" || command === "find_tickets")
      return [blocker];
    if (command === "show_ticket") return created;
    if (command === "create_ticket") {
      if (failCreate) {
        failCreate = false;
        throw new Error("Workspace temporarily unavailable");
      }
      return created;
    }
    return bridgeDefault(command);
  });
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  await openNewTicket();
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Dependent" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Status: Todo" }));
  fireEvent.click(screen.getByRole("option", { name: "In progress" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Blocked by: none" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  fireEvent.click(screen.getByRole("option", { name: /T-KQ1.*First/ }));
  fireEvent.keyDown(
    screen.getByRole("dialog", { name: "Blocked by choices" }),
    { key: "Escape" },
  );
  expect(
    bridge.invoke.mock.calls.filter(([command]) =>
      ["create_ticket", "add_dependency", "change_ticket"].includes(command),
    ),
  ).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByRole("dialog", { name: "New ticket" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Retry safely" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Retry safely" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const creates = bridge.invoke.mock.calls.filter(
    ([command]) => command === "create_ticket",
  );
  expect(creates).toHaveLength(2);
  expect(creates[0]?.[1]).toEqual(creates[1]?.[1]);
  expect(creates[0]?.[1]).toMatchObject({
    status: "In progress",
    blockers: ["T-KQ1"],
  });
  const links = bridge.invoke.mock.calls.filter(
    ([command]) => command === "add_dependency",
  );
  expect(links).toHaveLength(0);
  expect(screen.queryByRole("dialog", { name: "New ticket" })).toBeNull();
});

test("Capture keeps its editor open if the browser cannot verify a text draft", async () => {
  await import("@/features/markdown/MarkdownEditor");
  vi.useFakeTimers();
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "draft_retentions") return [];
    if (command === "draft_cutover_pending") return false;
    if (command === "retain_draft")
      throw { code: "workspace_read_only", message: "read-only" };
    return bridgeDefault(command);
  });
  render(
    <DraftRecoveryProvider>
      <App />
    </DraftRecoveryProvider>,
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.keyDown(window, { key: "N", ctrlKey: true, shiftKey: true });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  fireEvent.change(
    screen.getByRole("textbox", { name: "Your thought source" }),
    { target: { value: "Still here." } },
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(400);
  });
  const store = Storage.prototype.setItem;
  const blocked = vi
    .spyOn(Storage.prototype, "setItem")
    .mockImplementation(function (this: Storage, key, value) {
      if (key.startsWith("ticketd:capture-text-fallback:"))
        throw new Error("Browser storage is full");
      store.call(this, key, value);
    });
  try {
    fireEvent.click(
      screen.getByRole("button", { name: "Close and keep draft" }),
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByRole("dialog", { name: "New Document" })).toBeTruthy();
    expect(
      screen.getByRole("textbox", { name: "Your thought source" }),
    ).toHaveProperty("value", "Still here.");
    expect(screen.getByRole("button", { name: "Copy text" })).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "Close and keep draft" }),
    ).toBeNull();
  } finally {
    blocked.mockRestore();
  }
});

test.each([
  ["Agent skills", "Agent skills"],
  ["Workspace sync", "Workspace sync"],
])(
  "first run's %s action is also reachable in the palette",
  async (command, heading) => {
    bridge.invoke.mockImplementation(bridgeDefault);
    render(<App />);
    await screen.findByRole("region", { name: "Your workspace is ready" });
    fireEvent.click(screen.getByRole("button", { name: "Search or jump to…" }));
    const palette = await screen.findByRole("dialog", {
      name: "Go anywhere",
    });
    fireEvent.click(
      within(palette).getByRole("option", { name: new RegExp(command) }),
    );
    expect(
      await screen.findByRole("heading", { level: 1, name: heading }),
    ).toBeTruthy();
  },
);

test("Inbox palette actions share selected-entry read, reminder and Activity handlers", async () => {
  await import("@/features/markdown/MarkdownEditor");
  const ticket = bulkTicket(1);
  const due = "2020-01-01T00:00:00Z";
  let read = false;
  await renderBulk({
    latest_update: () => null,
    find_tickets: () => [ticket],
    show_ticket: () => ticket,
    reminder: () => due,
    inbox_attention: () => ({
      entries: [
        {
          id: 601,
          reference: "T-KQ1",
          title: "First",
          kind: "reminder",
          from_value: "",
          to_value: due,
          timestamp: "2026-11-16T00:00:00Z",
          editing_agent: null,
          read,
        },
      ],
      reviews: [],
      reminders: [{ reference: "T-KQ1", due_at: due }],
    }),
    set_inbox_read: ({ read: value }: { read: boolean }) => {
      read = value;
    },
  });
  const flush = () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  fireEvent.keyDown(document.body, { key: "g" });
  fireEvent.keyDown(document.body, { key: "i" });
  await flush();
  const row = screen.getByRole("button", {
    name: /T-KQ1.*First.*Your reminder/,
  });
  fireEvent.click(row);
  await flush();
  expect(read).toBe(true);
  async function command(name: string) {
    fireEvent.keyDown(row, { key: "k", ctrlKey: true });
    await flush();
    const palette = screen.getByRole("dialog", { name: "Go anywhere" });
    fireEvent.click(
      within(palette).getByRole("option", { name: new RegExp(name) }),
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(20);
    });
  }
  await command("Toggle Inbox read state");
  expect(read).toBe(false);
  expect(screen.getAllByRole("button", { name: "Undo" })).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await flush();
  expect(read).toBe(true);
  await command("Snooze reminder");
  expect(screen.getByRole("menu")).toBeTruthy();
  expect(screen.getByText("Snooze until")).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(200);
  });
  await command("Reply on this Ticket");
  expect(
    screen.getByRole("textbox", { name: "New update rich text" }).textContent,
  ).toContain("Your reminder is due");
});

test("Inbox loading announces its read without guessing urgency, then retains entries if refreshing fails", async () => {
  let finish: ((value: unknown) => void) | undefined;
  const pending = new Promise((resolve) => {
    finish = resolve;
  });
  let failRefresh = false;
  const due = "2020-01-01T00:00:00Z";
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "inbox_attention") {
      if (failRefresh) throw new Error("temporary inbox read failure");
      return pending;
    }
    if (command === "reminder") return due;
    return bridgeDefault(command, args);
  });
  vi.useFakeTimers();
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(screen.getByRole("button", { name: /^Inbox/ }));
  act(() => void vi.advanceTimersByTime(299));
  expect(screen.queryByRole("status", { name: "Loading Inbox" })).toBeNull();
  act(() => void vi.advanceTimersByTime(1));
  const inboxLoading = screen.getByRole("status", { name: "Loading Inbox" });
  expect(
    [...inboxLoading.querySelectorAll('[data-slot="skeleton"]')].every((el) =>
      el.hasAttribute("data-immediate"),
    ),
  ).toBe(true);
  expect(screen.queryByRole("heading", { name: /Needs you/ })).toBeNull();
  expect(screen.queryByText("You're all caught up")).toBeNull();
  await act(async () =>
    finish?.({
      entries: [
        {
          id: 1,
          reference: "T-KQ1",
          title: "Retained reminder",
          kind: "reminder",
          from_value: "",
          to_value: due,
          timestamp: due,
          read: false,
          editing_agent: null,
        },
      ],
      reviews: [],
      reminders: [{ reference: "T-KQ1", due_at: due }],
    }),
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const row = screen.getByRole("button", {
    name: /T-KQ1.*Retained reminder.*Your reminder/,
  });
  expect(screen.getByRole("heading", { name: /Needs you/ })).toBeTruthy();
  expect(screen.queryByRole("status", { name: "Loading Inbox" })).toBeNull();
  failRefresh = true;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(screen.getByText(/Couldn't load the Inbox/)).toBeTruthy();
  expect(
    screen.getByRole("button", {
      name: /T-KQ1.*Retained reminder.*Your reminder/,
    }),
  ).toBe(row);
  expect(screen.queryByText("You're all caught up")).toBeNull();
  expect(screen.queryByRole("status", { name: "Loading Inbox" })).toBeNull();
});

test.each(["Command line"])(
  "Settings %s keeps its last known setup state when Check again fails",
  async (page) => {
    let fail = false;
    let release!: () => void;
    const waiting = new Promise<void>((resolve) => {
      release = resolve;
    });
    bridge.invoke.mockImplementation(
      async (command: string, args?: Record<string, unknown>) => {
        if ((command === "check_cli" || command === "agent_skills") && fail) {
          await waiting;
          throw new Error("Synthetic check failure");
        }
        if (command === "agent_skills")
          return [
            {
              id: "codex",
              name: "Codex",
              path: "/fake/skills",
              detected: true,
              state: "not_installed",
              error: null,
            },
          ];
        return bridgeDefault(command, args);
      },
    );
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
    fireEvent.click(
      within(
        screen.getByRole("navigation", { name: "Settings sections" }),
      ).getByRole("button", { name: new RegExp(`^${page}`) }),
    );
    const known =
      page === "Command line"
        ? "Get the ticketd executable"
        : "Install for Codex";
    await screen.findByText(known);
    fail = true;
    fireEvent.click(screen.getByRole("button", { name: "Check again" }));
    expect(screen.getByText(known)).toBeTruthy();
    expect(
      screen
        .getByRole("button", { name: "Checking…" })
        .getAttribute("aria-disabled"),
    ).toBe("true");
    await act(async () => release());
    expect(await screen.findByRole("button", { name: "Retry" })).toBeTruthy();
    expect(screen.getByText(known)).toBeTruthy();
    const nav = screen.getByRole("navigation", { name: "Settings sections" });
    expect(
      within(nav).getAllByRole("img", { name: "Needs setup" }).length,
    ).toBeGreaterThan(0);
    fail = false;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await vi.waitFor(() =>
      expect(screen.queryByRole("button", { name: "Retry" })).toBeNull(),
    );
  },
);

test("Drive save Retry retains the unsaved interval and repeats its assignment", async () => {
  let settings = syncSettings();
  let fail = true;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "sync_status") return syncStatus();
      if (command === "sync_settings") return settings;
      if (command === "set_sync_settings") {
        if (fail) throw new Error("Synthetic save failure");
        settings = { ...settings, ...(args?.settings as object) };
        return settings;
      }
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
  fireEvent.click(
    within(
      screen.getByRole("navigation", { name: "Settings sections" }),
    ).getByRole("button", { name: "Workspace sync" }),
  );
  const interval = await screen.findByRole("textbox", {
    name: "Check for changes every",
  });
  fireEvent.change(interval, { target: { value: "45" } });
  fireEvent.blur(interval);
  expect(await screen.findByText("Not saved")).toBeTruthy();
  expect(interval).toHaveProperty("value", "45");
  expect(settings.poll_interval_secs).toBe(60);
  fail = false;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(
    await screen.findByText("Saved", { selector: ".sync-field-note" }),
  ).toBeTruthy();
  expect(settings.poll_interval_secs).toBe(45);
  const writes = bridge.invoke.mock.calls.filter(
    ([command]) => command === "set_sync_settings",
  );
  expect(writes).toHaveLength(2);
  expect(writes[1]).toEqual(writes[0]);
});

test("Chat Retry repeats a failed steer and removes only the refused queued item", async () => {
  const { ChatClientContext } = await import("@/features/chats/client");
  const { createMockChatClient, chatState } =
    await import("@/features/chats/mock-client");
  const client = createMockChatClient({
    chats: [
      {
        chat: chatState({
          id: "working-retry",
          title: "Working recovery",
          activity: "working",
          queue: [
            { id: "first", text: "First queued" },
            { id: "second", text: "Second queued" },
          ],
        }),
      },
    ],
  });
  const send = vi
    .spyOn(client, "send")
    .mockRejectedValueOnce(new Error("Synthetic steer failure"));
  const remove = vi
    .spyOn(client, "removeQueued")
    .mockRejectedValueOnce(new Error("Synthetic remove failure"));
  const queue = vi
    .spyOn(client, "queue")
    .mockRejectedValueOnce(new Error("Synthetic queue failure"));
  bridge.invoke.mockImplementation(bridgeDefault);
  render(
    <ChatClientContext value={client}>
      <App />
    </ChatClientContext>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Chats" }));
  fireEvent.click(
    await screen.findByRole("button", { name: /Working recovery,/ }),
  );
  const input = await screen.findByRole("textbox", { name: "Queue for Codex" });
  fireEvent.change(input, { target: { value: "Keep the steer" } });
  fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  await vi.waitFor(() => expect(send).toHaveBeenCalledTimes(2));
  expect(send.mock.calls[1]).toEqual(send.mock.calls[0]);
  await vi.waitFor(() => expect(input).toHaveProperty("value", ""));
  expect(document.activeElement).toBe(input);
  fireEvent.change(input, { target: { value: "Retry as Queue" } });
  fireEvent.keyDown(input, { key: "Enter" });
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  await vi.waitFor(() => expect(queue).toHaveBeenCalledTimes(2));
  expect(queue.mock.calls[1]).toEqual(queue.mock.calls[0]);
  expect(send).toHaveBeenCalledTimes(2);
  await vi.waitFor(() =>
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull(),
  );
  await vi.waitFor(() => expect(input).toHaveProperty("value", ""));
  fireEvent.click(
    screen.getAllByRole("button", { name: "Remove from queue" })[0]!,
  );
  expect(await screen.findByRole("button", { name: "Retry" })).toBeTruthy();
  expect(screen.getByText("First queued")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await vi.waitFor(() => expect(screen.queryByText("First queued")).toBeNull());
  expect(screen.getByText("Second queued")).toBeTruthy();
  expect(document.activeElement).toBe(input);
  expect(remove.mock.calls).toEqual([
    ["working-retry", "first"],
    ["working-retry", "first"],
  ]);
  send.mockRejectedValueOnce(new Error("Synthetic uncertain submission"));
  fireEvent.change(input, { target: { value: "Keep the uncertain draft" } });
  fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
  await screen.findByRole("button", { name: "Retry" });
  act(() =>
    client.patch("working-retry", {
      problem: { kind: "uncertain_delivery", message_id: "unconfirmed" },
    }),
  );
  await vi.waitFor(() =>
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull(),
  );
  fireEvent.keyDown(input, { key: "Enter" });
  expect(send).toHaveBeenCalledTimes(3);
  expect(input).toHaveProperty("value", "Keep the uncertain draft");
});

test("Export Retry saves to the failed path and cancelling a new export keeps that result", async ({
  onTestFinished,
}) => {
  const path = "/synthetic/export.json";
  const { workspaceClient } = await import("@/lib/api/workspace");
  const choose = vi
    .spyOn(workspaceClient, "chooseSavePath")
    .mockResolvedValueOnce(path)
    .mockResolvedValueOnce(null);
  onTestFinished(() => choose.mockRestore());
  let destinationFull = true;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      if (command === "export_workspace") {
        if (destinationFull) throw new Error("Synthetic export failure");
        return;
      }
      return bridgeDefault(command, args);
    },
  );
  const exportWrites = () =>
    bridge.invoke.mock.calls.filter(
      ([command]) => command === "export_workspace",
    );
  const write = ["export_workspace", { path }];
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
  fireEvent.click(
    within(
      screen.getByRole("navigation", { name: "Settings sections" }),
    ).getByRole("button", { name: "Backups & export" }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Export…" }));
  const retry = await screen.findByRole("button", { name: "Retry" });
  expect(exportWrites()).toEqual([write]);
  expect(screen.queryByText("Export saved")).toBeNull();
  destinationFull = false;
  fireEvent.click(retry);
  expect((await screen.findByText("Export saved")).textContent).toBe(
    `Export saved to ${path}`,
  );
  expect(choose).toHaveBeenCalledTimes(1);
  expect(exportWrites()).toEqual([write, write]);

  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Export…" }));
  });
  expect(choose).toHaveBeenCalledTimes(2);
  expect(choose.mock.calls[1]?.[0].defaultPath).toBe(path);
  expect(exportWrites()).toEqual([write, write]);
  expect(screen.getByText("Export saved").textContent).toBe(
    `Export saved to ${path}`,
  );
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
});

test("a delayed Linked read keeps loading feedback until relationships resolve", async () => {
  let resolveRead: (value: unknown) => void = () => {};
  const pending = new Promise((resolve) => {
    resolveRead = resolve;
  });
  await renderBulk({
    find_tickets: [bulkTicket(1)],
    show_ticket: bulkTicket(1),
    contextual_relationships: () => pending,
  });
  fireEvent.click(screen.getByRole("button", { name: /First/ }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1000);
  });
  expect(
    screen.getByRole("status", { name: "Loading relationships" }),
  ).toBeTruthy();
  expect(screen.queryByText("Couldn't load relationships")).toBeNull();
  await act(async () => {
    resolveRead(bridgeDefault("contextual_relationships"));
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(
    screen.queryByRole("status", { name: "Loading relationships" }),
  ).toBeNull();
});

test("unknown relationship failures keep raw text behind Details and structured causes stay actionable", async () => {
  const user = userEvent.setup();
  const current = bulkTicket(1, { title: "Failure privacy outcome" });
  let failure: unknown = new Error("SYNTHETIC_RAW_SECRET");
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "find_tickets") return [current];
    if (command === "show_ticket") return current;
    if (command === "contextual_relationships") throw failure;
    return bridgeDefault(command);
  });
  render(<App />);
  await user.click(
    await screen.findByRole("button", { name: /Failure privacy outcome/ }),
  );
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("Couldn't load relationships");
  expect(alert.textContent).not.toContain("SYNTHETIC_RAW_SECRET");
  expect(screen.queryByText("SYNTHETIC_RAW_SECRET")).toBeNull();
  await user.click(within(alert).getByRole("button", { name: "Details" }));
  expect(within(alert).getByText(/SYNTHETIC_RAW_SECRET/)).toBeTruthy();
  await user.click(within(alert).getByRole("button", { name: "Details" }));
  failure = { code: "not_found", message: "SYNTHETIC_MISSING_RECORD" };
  await user.click(within(alert).getByRole("button", { name: "Retry" }));
  expect(await screen.findByText("It was deleted or moved.")).toBeTruthy();
  expect(screen.queryByText("SYNTHETIC_MISSING_RECORD")).toBeNull();
  expect(within(alert).queryByRole("button", { name: "Retry" })).toBeNull();
});

test("pointer Delete removes existing evidence directly and Undo restores its history", async () => {
  const user = userEvent.setup();
  const current = bulkTicket(1, { title: "Pointer evidence outcome" });
  const original = {
    id: "branch-evidence",
    kind: "branch",
    name: "Branch",
    value: "feature/retained",
    editing_agent: "codex",
    created_at: "2026-11-16T00:00:00Z",
    updated_at: "2026-11-16T00:00:00Z",
    versions: [
      {
        id: "older-branch",
        kind: "branch",
        name: "Branch",
        value: "feature/earlier",
        editing_agent: "claude-code",
        updated_at: "2026-11-15T00:00:00Z",
      },
    ],
  };
  let items = [original];
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "find_tickets") return [current];
    if (command === "show_ticket") return current;
    if (command === "ticket_evidence_page")
      return { items, total: items.length };
    if (command === "delete_evidence") {
      items = [];
      return;
    }
    if (command === "undo_evidence_removal") {
      items = [original];
      return;
    }
    return bridgeDefault(command);
  });
  render(<App />);
  await user.click(
    await screen.findByRole("button", { name: /Pointer evidence outcome/ }),
  );
  // jsdom's zero-sized resize handle sits at (0, 0); use a point outside it.
  await user.pointer({
    target: await screen.findByRole("button", { name: "Actions for Branch" }),
    coords: { clientX: 100, clientY: 100 },
    keys: "[MouseLeft]",
  });
  await user.click(
    await screen.findByRole("menuitem", { name: "Delete" }, { timeout: 1500 }),
  );
  const undo = await screen.findByRole("button", { name: "Undo" });
  // Pause the notification while the test checks the removed row and dialog.
  act(() => undo.focus());
  expect(
    screen.queryByRole("button", { name: "Actions for Branch" }),
  ).toBeNull();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  await user.click(undo);
  expect(
    await screen.findByRole("button", { name: "Actions for Branch" }),
  ).toBeTruthy();
  expect(screen.getByText("feature/retained")).toBeTruthy();
  await user.click(screen.getByRole("button", { name: "2 versions" }));
  expect(screen.getByText("feature/earlier")).toBeTruthy();
  const removal = bridge.invoke.mock.calls.find(
    ([command]) => command === "delete_evidence",
  );
  expect(bridge.invoke).toHaveBeenCalledWith("undo_evidence_removal", {
    deletionRequestId: (removal?.[1] as { requestId: string }).requestId,
  });
});

test("Activity folds recorded changes between authored updates and expands every record in order", async () => {
  const user = userEvent.setup();
  const current = bulkTicket(1, { title: "Folded history outcome" });
  const automatic = (
    id: number,
    kind: string,
    from_value: string,
    to_value: string,
    hour: number,
  ) => ({
    type: "automatic",
    id,
    event: {
      kind,
      from_value,
      to_value,
      timestamp: `2026-11-15T${hour}:00:00Z`,
      editing_agent: "codex",
    },
  });
  const authored = (id: string, brief: string, hour: number) => ({
    type: "authored",
    activity: {
      id,
      ticket_id: current.id,
      brief,
      reported_at: `2026-11-15T${hour}:00:00Z`,
      updated_at: `2026-11-15T${hour}:00:00Z`,
      editing_agent: null,
      supporting_document_id: null,
    },
  });
  const feed = [
    automatic(8, "status", "Todo", "In progress", 18),
    automatic(7, "evidence", "", "Review proof", 17),
    automatic(6, "relationship:related", "", "T-KQ4", 16),
    authored("newer-update", "Latest authored outcome", 15),
    automatic(4, "plan", "", "plan-before-update", 14),
    automatic(3, "dependency", "", "T-KQ3", 13),
    authored("older-update", "Earlier authored outcome", 12),
  ];
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "find_tickets") return [current];
    if (command === "show_ticket") return current;
    if (command === "activity_feed") return feed;
    return bridgeDefault(command);
  });
  render(<App />);
  await user.click(
    await screen.findByRole("button", { name: /Folded history outcome/ }),
  );
  await user.click(await screen.findByRole("radio", { name: "All" }));
  const timeline = await screen.findByRole("list", {
    name: "Activity timeline",
  });
  const newer = within(timeline).getByRole("button", { name: /^3 changes:/ });
  const older = within(timeline).getByRole("button", { name: /^2 changes:/ });
  expect(newer.getAttribute("aria-expanded")).toBe("false");
  expect(
    within(timeline).queryByText("Added evidence “Review proof”"),
  ).toBeNull();
  const topLevel = within(timeline)
    .getAllByRole("listitem")
    .map((row) => row.textContent);
  expect(topLevel).toHaveLength(4);
  expect(topLevel[0]).toContain("3 changes:");
  expect(topLevel[1]).toContain("Latest authored outcome");
  expect(topLevel[2]).toContain("2 changes:");
  expect(topLevel[3]).toContain("Earlier authored outcome");
  expect(
    within(
      screen.getAllByRole("article", { name: "Update by you" })[0]!,
    ).getByText("Latest"),
  ).toBeTruthy();
  newer.focus();
  await user.keyboard("{Enter}");
  expect(newer.getAttribute("aria-expanded")).toBe("true");
  expect(within(timeline).getByText("Status Todo → In progress")).toBeTruthy();
  expect(
    within(timeline).getByText("Added evidence “Review proof”"),
  ).toBeTruthy();
  expect(within(timeline).getByText("Linked as related to T-KQ4")).toBeTruthy();
  await user.click(older);
  expect(
    within(timeline).getByText("Plan set to plan-before-update"),
  ).toBeTruthy();
  expect(within(timeline).getByText("Blocked by T-KQ3")).toBeTruthy();
  await user.click(screen.getByRole("radio", { name: "Updates" }));
  expect(
    within(timeline).queryByRole("button", { name: /changes:/ }),
  ).toBeNull();
  expect(within(timeline).getByText("Latest authored outcome")).toBeTruthy();
  expect(within(timeline).getByText("Earlier authored outcome")).toBeTruthy();
});

test("Evidence announces a pending initial read without claiming empty and retains known records on refresh", async () => {
  vi.useFakeTimers();
  const current = bulkTicket(1, { title: "Delayed evidence outcome" });
  const record = {
    id: "delayed-evidence",
    kind: "branch",
    name: "Known branch",
    value: "feature/known",
    editing_agent: null,
    created_at: "2026-11-16T00:00:00Z",
    updated_at: "2026-11-16T00:00:00Z",
  };
  let resolve: (items: (typeof record)[]) => void = () => {};
  const firstRead = new Promise<(typeof record)[]>((done) => {
    resolve = done;
  });
  let initial = true;
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "find_tickets") return [current];
    if (command === "show_ticket") return current;
    if (command === "ticket_evidence_page")
      return initial
        ? firstRead.then((items) => ({ items, total: items.length }))
        : { items: [record], total: 1 };
    return bridgeDefault(command);
  });
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  fireEvent.click(
    screen.getByRole("button", { name: /Delayed evidence outcome/ }),
  );
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  const evidence = screen.getByRole("region", { name: "Evidence" });
  expect(
    within(evidence).getByRole("status", { name: "Loading evidence" }),
  ).toBeTruthy();
  expect(within(evidence).queryByText("No evidence yet.")).toBeNull();
  await act(async () => {
    initial = false;
    resolve([record]);
  });
  expect(
    within(evidence).getByRole("button", {
      name: "Actions for Known branch",
    }),
  ).toBeTruthy();
  expect(
    within(evidence).queryByRole("status", { name: "Loading evidence" }),
  ).toBeNull();
  // A later read can fail without turning already observed records into loading or empty.
  bridge.invoke.mockImplementation((command: string) => {
    if (command === "find_tickets") return [current];
    if (command === "show_ticket") return current;
    if (command === "ticket_evidence_page")
      throw new Error("SYNTHETIC_REFRESH_FAILURE");
    return bridgeDefault(command);
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  vi.useRealTimers();
  expect(within(evidence).getByRole("alert")).toBeTruthy();
  expect(
    within(evidence).getByRole("button", { name: "Actions for Known branch" }),
  ).toBeTruthy();
  expect(
    within(evidence).queryByRole("status", { name: "Loading evidence" }),
  ).toBeNull();
});

test("an unknown Plan archive failure keeps raw diagnostics behind Details on the status line", async () => {
  const user = userEvent.setup();
  const plan = {
    id: "private-archive",
    name: "Private archive",
    archived: false,
  };
  bridge.invoke.mockImplementation((command: string, args?: object) => {
    if (command === "list_plans") return [plan];
    if (command === "show_plan") {
      const view = bridgeDefault(command, args) as { plan: object };
      return { ...view, plan };
    }
    if (command === "change_plan") throw new Error("SYNTHETIC_ARCHIVE_RAW");
    return bridgeDefault(command, args);
  });
  render(<App />);
  await user.click(
    await screen.findByRole("button", { name: "Private archive" }),
  );
  const actions = await screen.findByRole("button", { name: "Plan actions" });
  actions.focus();
  await user.keyboard("{Enter}");
  await user.click(
    await screen.findByRole("menuitem", { name: "Archive Plan" }),
  );
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("Couldn't archive Private archive");
  expect(alert.textContent).not.toContain("SYNTHETIC_ARCHIVE_RAW");
  await user.click(within(alert).getByRole("button", { name: "Details" }));
  expect(await screen.findByText("SYNTHETIC_ARCHIVE_RAW")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
});

test.each([
  ["All tickets", "find_tickets"],
  ["Documents", "current_work_documents"],
  ["Files", "current_work_attachments"],
] as const)(
  "%s keeps its initial count unknown through failure and recovers to known empty",
  async (name, read) => {
    let rejectRead: ((reason: unknown) => void) | undefined;
    let recovered = false;
    const pending = new Promise((_, reject) => {
      rejectRead = reject;
    });
    bridge.invoke.mockImplementation((command: string, args) => {
      if (command === "workspace_info")
        return { tickets: 14, documents: 0, projects: 0, active_plans: 0 };
      if (command === read && !recovered) return pending;
      return bridgeDefault(command, args);
    });
    render(<App />);
    if (name === "Files") {
      await screen.findByRole("button", { name: "Artifacts" });
      await openFiles();
    } else fireEvent.click(await screen.findByRole("button", { name }));
    const heading = await screen.findByRole("heading", { name });
    const header = heading.closest("header")!;
    const count = () =>
      name === "All tickets"
        ? heading.parentElement!.querySelector(':scope > [data-slot="count"]')
        : header.parentElement!.querySelector('[data-slot="count"]');
    await vi.waitFor(() =>
      expect(
        bridge.invoke.mock.calls.some(([command]) => command === read),
      ).toBe(true),
    );
    if (name === "All tickets")
      await within(header).findByRole("button", {
        name: "Filter by Ready, 0 tickets",
      });
    expect(count()).toBeNull();
    if (name === "All tickets")
      expect(screen.queryByText("No tickets yet")).toBeNull();
    await act(async () => rejectRead?.(new Error("initial unavailable")));
    const retry = await screen.findByRole("button", { name: "Retry" });
    expect(count()).toBeNull();
    if (name === "All tickets")
      expect(screen.queryByText("No tickets yet")).toBeNull();
    recovered = true;
    fireEvent.click(retry);
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
      if (name === "All tickets")
        expect(screen.getByText("No tickets yet")).toBeTruthy();
      else expect(count()?.textContent).toBe("0");
    });
  },
);

test("Plans initial read stays unknown, retries its own failure and recovers its rows", async () => {
  let rejectRead: ((reason: unknown) => void) | undefined;
  const pending = new Promise((_, reject) => {
    rejectRead = reject;
  });
  let fail = true;
  const plan = {
    id: "read-plan",
    name: "Known Plan",
    archived: false,
    purpose: "Known purpose",
  };
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "list_plans") return fail ? pending : [plan];
    if (command === "show_plan")
      return { plan, counts: counted({}), members: [], documents: [] };
    return bridgeDefault(command, args);
  });
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Search or jump to…" }),
  );
  fireEvent.click(await screen.findByRole("option", { name: /^Plans/ }));
  expect(screen.queryByText("No Plans yet")).toBeNull();
  expect(screen.queryByRole("status", { name: "Loading Plans" })).toBeNull();
  expect(
    await screen.findByRole("status", { name: "Loading Plans" }),
  ).toBeTruthy();
  await act(async () => rejectRead?.(new Error("Plans unavailable")));
  const retry = await screen.findByRole("button", { name: "Retry" });
  expect(screen.queryByText("No Plans yet")).toBeNull();
  fail = false;
  fireEvent.click(retry);
  expect(
    await screen.findByRole("button", { name: "Open Plan Known Plan" }),
  ).toBeTruthy();
});

test("Workspace graph filters count matching records while retaining structural Plan membership", async () => {
  graphAvailability.workspaceGraphEnabled = true;
  const user = userEvent.setup();
  const plan = {
    id: "filter-island",
    name: "Filtered island",
    archived: false,
  };
  const tickets = [
    bulkTicket(1, { title: "Unique match", plan_id: plan.id }),
    bulkTicket(2, {
      title: "Second member",
      plan_id: plan.id,
      status: "Done",
      prerequisites: [
        {
          reference: "T-KQ1",
          title: "Unique match",
          status: "Todo",
          trashed: false,
          unresolved: true,
        },
      ],
    }),
  ];
  const doc = {
    id: "filter-doc",
    kind: "document",
    label: "Island spec",
    state: null,
    trashed: false,
    activity_detail: false,
  };
  const all = [
    {
      id: plan.id,
      kind: "plan",
      label: plan.name,
      state: "Active",
      trashed: false,
      activity_detail: false,
    },
    doc,
    ...tickets.map((ticket) => ({
      id: ticket.id,
      kind: "ticket",
      label: `${ticket.reference} · ${ticket.title}`,
      ticket_reference: ticket.reference,
      state: ticket.status,
      trashed: false,
      activity_detail: false,
    })),
  ];
  bridge.invoke.mockImplementation(
    (command: string, args: Record<string, unknown>) => {
      if (command === "list_plans") return [plan];
      if (command === "find_tickets") return tickets;
      if (command === "show_ticket")
        return tickets.find((t) => t.reference === args.reference);
      if (command === "show_plan")
        return {
          plan,
          counts: counted({ todo: 1, done: 1 }),
          members: tickets,
          documents: [{ id: doc.id, heading: doc.label, trashed: false }],
        };
      if (command === "workspace_graph") {
        const request = args.request as {
          kind: string | null;
          search: string | null;
          relationship: string | null;
          hydrate_only: boolean;
          visible_ids: string[];
        };
        const matches = all.filter(
          (node) =>
            (!request.kind || node.kind === request.kind) &&
            (!request.search || node.label.includes(request.search)),
        );
        const nodes = matches.filter(
          (node) =>
            (!request.hydrate_only || request.visible_ids.includes(node.id)) &&
            (!request.relationship || tickets.some((t) => t.id === node.id)),
        );
        return {
          nodes,
          edges:
            nodes.some((node) => node.id === tickets[0]!.id) &&
            nodes.some((node) => node.id === tickets[1]!.id)
              ? [
                  {
                    source: tickets[0]!.id,
                    target: tickets[1]!.id,
                    kind: "blocks",
                    explanation: null,
                  },
                ]
              : [],
          total: matches.length,
          next_cursor: null,
          omitted: false,
          omitted_groups: [],
          node_tags: {},
        };
      }
      return bridgeDefault(command, args);
    },
  );
  render(<App />);
  await user.click(
    await screen.findByRole("button", { name: "Workspace graph" }),
  );
  const graph = screen.getByRole("region", { name: "Workspace graph" });
  await within(graph).findByText("2 tickets, 1 Document");
  await user.click(within(graph).getByRole("button", { name: "Filter" }));
  fireEvent.keyDown(screen.getByRole("combobox", { name: "Type: All" }), {
    key: "Enter",
  });
  await user.click(screen.getByRole("option", { name: "Tickets" }));
  await vi.waitFor(() =>
    expect(within(graph).getByText("2 items · 1 connection")).toBeTruthy(),
  );
  expect(within(graph).getByText("2 tickets, 0 Documents")).toBeTruthy();
  await user.keyboard("{Escape}");
  await user.click(within(graph).getByRole("radio", { name: "List" }));
  // A graph shown whole is counted once, by the header.
  expect(within(graph).getByText("2 items · 1 connection")).toBeTruthy();
  expect(within(graph).queryByText(/Showing 2 of 2 items/)).toBeNull();
  expect(
    graph.querySelectorAll(".cgraph-scroll .cgraph-rows > li"),
  ).toHaveLength(2);
  await user.click(within(graph).getByRole("button", { name: "Filter" }));
  fireEvent.change(screen.getByLabelText("Search"), {
    target: { value: "Unique" },
  });
  await vi.waitFor(() =>
    expect(within(graph).getByText("1 item · 0 connections")).toBeTruthy(),
  );
  fireEvent.change(screen.getByLabelText("Search"), { target: { value: "" } });
  for (const [before, next] of [
    ["Tickets", "Documents"],
    ["Documents", "Plans"],
  ] as const) {
    fireEvent.keyDown(
      screen.getByRole("combobox", { name: `Type: ${before}` }),
      { key: "Enter" },
    );
    await user.click(screen.getByRole("option", { name: next }));
    await vi.waitFor(() =>
      expect(within(graph).getByText("1 item · 0 connections")).toBeTruthy(),
    );
    expect(
      graph.querySelectorAll(".cgraph-scroll .cgraph-rows > li"),
    ).toHaveLength(1);
  }
  fireEvent.keyDown(screen.getByRole("combobox", { name: "Type: Plans" }), {
    key: "Enter",
  });
  await user.click(screen.getByRole("option", { name: "All" }));
  fireEvent.keyDown(
    screen.getByRole("combobox", { name: "Relationship: All" }),
    { key: "Enter" },
  );
  await user.click(screen.getByRole("option", { name: "Blocks" }));
  await user.keyboard("{Escape}");
  await user.click(within(graph).getByRole("radio", { name: "Graph" }));
  await within(graph).findByText("2 tickets, 0 Documents");
  expect(within(graph).queryByText(/Not in a Plan/)).toBeNull();
});

test("supporting Document open failure survives an unrelated browse success and retries the intended reader", async () => {
  const current = bulkTicket(1, { title: "Supporting reader outcome" });
  const doc = {
    id: "support-open",
    title: "Supporting context",
    body: "Recovered supporting paragraph",
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  };
  let rejectOpen: ((reason: unknown) => void) | undefined;
  let finishBrowse: ((value: unknown) => void) | undefined;
  const openRead = new Promise((_, reject) => {
    rejectOpen = reject;
  });
  const browse = new Promise((resolve) => {
    finishBrowse = resolve;
  });
  let retry = false;
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "find_tickets") return [current];
    if (command === "show_ticket") return current;
    if (command === "search_documents")
      return [
        {
          id: doc.id,
          heading: doc.title,
          updated_at: doc.updated_at,
          trashed: false,
        },
      ];
    if (command === "show_document") return doc;
    if (command === "open_document") return retry ? doc : openRead;
    if (command === "recent_documents") return browse;
    if (command === "document_tags") return [];
    if (command === "document_version") return [doc.updated_at, false];
    return bridgeDefault(command, args);
  });
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Search or jump to…" }),
  );
  const search = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  fireEvent.change(search, { target: { value: "Supporting context" } });
  fireEvent.click(
    await screen.findByRole("option", { name: /Supporting context/ }),
  );
  await act(async () => rejectOpen?.(new Error("Open unavailable")));
  await act(async () =>
    finishBrowse?.([{ id: "known-browse", heading: "Known browse record" }]),
  );
  const retryButton = await screen.findByRole("button", { name: "Retry" });
  expect(screen.getByText(/Couldn't open the Document/)).toBeTruthy();
  expect(screen.queryByText(doc.body)).toBeNull();
  retry = true;
  fireEvent.click(retryButton);
  expect(await screen.findByText(doc.body)).toBeTruthy();
  expect(
    bridge.invoke.mock.calls
      .filter(([command]) => command === "open_document")
      .map(([, args]) => args),
  ).toEqual([{ id: doc.id }, { id: doc.id }]);
});

test.each(["All tickets", "Plans", "Documents", "Files"] as const)(
  "%s retains known content and counts when a background read fails",
  async (name) => {
    // Documents opens on Current work here, its own read.
    localStorage.removeItem("ticketd.preferences");
    const ticket = bulkTicket(1, { title: "Cached ticket" });
    const plan = { id: "cached-plan", name: "Cached Plan", archived: false };
    const file = {
      id: "cached-file",
      display_name: "cached.txt",
      original_filename: "cached.txt",
      size_bytes: 5,
      kind: "local_snapshot",
      locator: "fixture/cached.txt",
      added_at: "2026-11-01T00:00:00Z",
    };
    let fail = false;
    const read = {
      "All tickets": "find_tickets",
      Plans: "list_plans",
      Documents: "current_work_documents",
      Files: "current_work_attachments",
    }[name];
    bridge.invoke.mockImplementation((command: string, args) => {
      if (command === read && fail) throw new Error("Cached read unavailable");
      if (command === "workspace_info")
        return { tickets: 1, documents: 1, projects: 0, active_plans: 1 };
      if (command === "find_tickets") return [ticket];
      if (command === "count_tickets")
        return { ...counted({ todo: 1 }), total: 1 };
      if (command === "list_plans") return [plan];
      if (command === "show_plan")
        return { plan, counts: counted({}), members: [], documents: [] };
      if (command === "current_work_documents")
        return {
          groups: [
            {
              plan: null,
              documents: [{ id: "cached-doc", heading: "Cached Document" }],
            },
          ],
          finished: 0,
          unlinked: 0,
          trashed: 0,
        };
      if (command === "current_work_attachments")
        return {
          groups: [
            {
              plan: null,
              files: [
                {
                  attachment: file,
                  family: "text",
                  home: {
                    kind: "document",
                    id: "cached-doc",
                    title: "Cached Document",
                    plan: null,
                    spec: false,
                  },
                  used_in: 1,
                  legacy_drafts_pending: false,
                  pdf_pages: null,
                  opened: true,
                  last_opened_at: "2026-11-28T00:00:00.000Z",
                },
              ],
            },
          ],
          current: 1,
          finished: 0,
          unused: 0,
          unused_size_bytes: 0,
        };
      return bridgeDefault(command, args);
    });
    vi.useFakeTimers();
    render(<App />);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    if (name === "Files") await openFiles();
    else fireEvent.click(screen.getByRole("button", { name }));
    await act(async () => {});
    const header = screen.getByRole("heading", { name }).closest("header")!;
    const countHost =
      name === "Documents" || name === "Files" ? header.parentElement! : header;
    expect(countHost.querySelector('[data-slot="count"]')?.textContent).toMatch(
      /^1/,
    );
    fail = true;
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(countHost.querySelector('[data-slot="count"]')?.textContent).toMatch(
      /^1/,
    );
    expect(
      screen.getAllByText(
        {
          "All tickets": "Cached ticket",
          Plans: "Cached Plan",
          Documents: "Cached Document",
          Files: "cached.txt",
        }[name],
      ).length,
    ).toBeGreaterThan(0);
  },
);

test("Plan Add tickets returns focus to its opener after keyboard dismissal", async () => {
  const user = userEvent.setup();
  const plan = { id: "P-focus", name: "Focus Plan", archived: false };
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (command === "list_plans") return [plan];
    if (command === "show_plan")
      return { plan, counts: counted({}), members: [], documents: [] };
    return bridgeDefault(command, args as undefined);
  });
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /^Focus Plan/ }));
  // An empty Plan's Overview offers Add tickets in its empty state.
  const add = await screen.findByRole("button", { name: "Add tickets" });
  await user.click(add);
  await screen.findByRole("dialog", { name: "Add tickets to Focus Plan" });
  await user.keyboard("{Escape}");
  await vi.waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await vi.waitFor(() => expect(document.activeElement).toBe(add));
});

test("a Plan's header sits over its list pane, folded, while a ticket is open beside it", async ({
  onTestFinished,
}) => {
  const user = userEvent.setup();
  const plan = { id: "P-beside", name: "Beside Plan", archived: false };
  const tickets = [1, 2].map((index) =>
    bulkTicket(index, { plan_id: plan.id }),
  );
  bridge.invoke.mockImplementation((command: string, args: unknown) => {
    if (command === "list_plans") return [plan];
    if (command === "find_tickets") return tickets;
    if (command === "show_ticket") return tickets[0];
    if (command === "show_plan")
      return {
        plan,
        counts: counted({ todo: 2 }),
        members: tickets,
        documents: [],
      };
    return bridgeDefault(command, args as undefined);
  });
  const planHeader = watchPlanHeaderWidth();
  onTestFinished(planHeader.restore);
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /^Beside Plan/ }));
  await user.click(await screen.findByRole("radio", { name: "List" }));
  // Nothing open: the full header over the whole panel.
  const full = (
    await screen.findByRole("radiogroup", { name: "Plan view" })
  ).closest("header")!;
  expect(full.closest(".ticket-list")).toBeNull();

  await user.click(await screen.findByRole("button", { name: /First/ }));
  // Opening a ticket from Plan List opens it in the Plan's Tabs panel while
  // keeping the Plan header full-width over the List.
  expect(
    await screen.findByRole("button", { name: "Open T-KQ1 as main view" }),
  ).toBeTruthy();
  // Beside the Tabs panel the Plan's view switch folds into a menu in the same row.
  act(() => planHeader.narrow());
  const header = screen
    .getByRole("button", { name: "Plan actions" })
    .closest("header") as HTMLElement;
  expect(
    within(header).getByRole("button", { name: "Plan actions" }),
  ).toBeTruthy();
  expect(
    within(header).getByRole("heading", { name: "Beside Plan" }),
  ).toBeTruthy();
  await user.click(
    within(header).getByRole("button", {
      name: /^(Overview|List|Board|Flow)$/,
    }),
  );
  await user.click(await screen.findByRole("menuitemradio", { name: "Board" }));
  await vi.waitFor(() =>
    expect(
      within(header)
        .getByRole("button", { name: "Board" })
        .getAttribute("aria-expanded"),
    ).toBe("false"),
  );
});

test("Activity Delete update transfers menu focus to safe confirmation and retries the same update", async () => {
  const user = userEvent.setup();
  const { finishExit, restore } = dialogAnimationSignals(["popover-content"]);
  try {
    const ticket = bulkTicket(1, { id: "activity-delete-focus" });
    let deleted = false;
    let fail = true;
    const activity = {
      id: "delete-owned",
      ticket_id: ticket.id,
      brief: "Authored outcome to remove",
      reported_at: "2026-11-16T00:00:00Z",
      updated_at: "2026-11-16T00:00:00Z",
      editing_agent: null,
      supporting_document_id: "kept-details",
    };
    bridge.invoke.mockImplementation((command: string, args) => {
      if (command === "find_tickets") return [ticket];
      if (command === "show_ticket") return ticket;
      if (command === "activity_feed")
        return deleted ? [] : [{ type: "authored", activity }];
      if (command === "show_document")
        return {
          id: "kept-details",
          title: "Kept details",
          body: "Supporting text",
          created_at: activity.reported_at,
          updated_at: activity.updated_at,
          trashed: false,
        };
      if (command === "delete_activity") {
        if (fail) throw new Error("Temporary write unavailable");
        deleted = true;
        return;
      }
      return bridgeDefault(command, args);
    });
    render(<App />);
    await user.click(await screen.findByRole("button", { name: /First/ }));
    const actions = await screen.findByRole("button", {
      name: /Actions for update from/,
    });
    actions.focus();
    await user.keyboard("{Enter}");
    await user.click(
      await screen.findByRole(
        "menuitem",
        { name: "Delete update…" },
        { timeout: 1500 },
      ),
    );
    let confirm = await screen.findByRole("alertdialog", {
      name: "Delete this update?",
    });
    expect(
      within(confirm).getByText("Its details stay in Documents."),
    ).toBeTruthy();
    await vi.waitFor(() =>
      expect(document.activeElement).toBe(
        within(confirm).getByRole("button", { name: "Cancel" }),
      ),
    );
    await user.keyboard("{Escape}");
    expect(confirm.isConnected).toBe(true);
    finishExit(confirm);
    await vi.waitFor(() =>
      expect(screen.queryByRole("alertdialog")).toBeNull(),
    );
    await vi.waitFor(() => expect(document.activeElement).toBe(actions));
    actions.focus();
    await user.keyboard("{Enter}");
    await user.keyboard("{End}{Enter}");
    confirm = await screen.findByRole("alertdialog", {
      name: "Delete this update?",
    });
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "Write an update…" }));
    await screen.findByRole("textbox", { name: "New update rich text" });
    await user.click(
      screen.getByRole("button", { name: "Edit Markdown source" }),
    );
    const newer = screen.getByRole("textbox", { name: "New update source" });
    fireEvent.change(newer, { target: { value: "Newer retained outcome" } });
    newer.focus();
    finishExit(confirm);
    await user.keyboard("{End}!");
    await vi.waitFor(() => expect(confirm.isConnected).toBe(false));
    await vi.waitFor(() => expect(document.activeElement).toBe(newer));
    expect(newer).toHaveProperty("value", "Newer retained outcome!");
    actions.focus();
    await user.keyboard("{Enter}{End}{Enter}");
    confirm = await screen.findByRole("alertdialog", {
      name: "Delete this update?",
    });
    await user.click(
      within(confirm).getByRole("button", { name: "Delete update" }),
    );
    expect(
      await within(confirm).findByText(/Couldn't delete the update/),
    ).toBeTruthy();
    expect(screen.getByText(activity.brief)).toBeTruthy();
    fail = false;
    await user.click(
      within(confirm).getByRole("button", { name: "Delete update" }),
    );
    await vi.waitFor(() =>
      expect(screen.queryByText(activity.brief)).toBeNull(),
    );
    const calls = bridge.invoke.mock.calls.filter(
      ([command]) => command === "delete_activity",
    );
    expect(calls).toHaveLength(2);
    expect(calls.map(([, args]) => args)).toEqual([
      { reference: ticket.reference, id: activity.id },
      { reference: ticket.reference, id: activity.id },
    ]);
  } finally {
    restore();
  }
});

test("Plan multi-add is one retryable atomic request and Undo resumes only unfinished original Plans", async () => {
  const user = userEvent.setup();
  const plan = { id: "P-add", name: "Atomic Plan", archived: false };
  const tickets = [bulkTicket(1), bulkTicket(2, { plan_id: "P-original" })].map(
    (ticket) => ({
      ...ticket,
      title: ticket.title ?? "",
      plan_id: ticket.plan_id as string | null,
    }),
  );
  const requests = new Map<string, unknown>();
  let failAdd = true;
  let loseResponse = true;
  let failUndo = true;
  let loseUndoResponse = true;
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "list_plans")
      return [
        plan,
        { id: "P-original", name: "Original Plan", archived: false },
      ];
    if (command === "find_tickets" || command === "search_tickets")
      return tickets;
    if (command === "show_plan")
      return {
        plan,
        counts: counted({
          todo: tickets.filter((t) => t.plan_id === plan.id).length,
        }),
        members: tickets.filter((t) => t.plan_id === plan.id),
        documents: [],
      };
    if (command === "bulk_change") {
      const request = args as {
        references: string[];
        change: { plan_id: string | null };
        requestId: string;
      };
      if (requests.has(request.requestId))
        return requests.get(request.requestId);
      if (
        request.change.plan_id === plan.id &&
        failAdd &&
        request.references.includes("T-KQ2")
      )
        throw new Error("Atomic member validation failed");
      if (request.change.plan_id === "P-original" && failUndo)
        throw new Error("Original Plan temporarily unavailable");
      const selected = tickets.filter((t) =>
        request.references.includes(t.reference),
      );
      for (const ticket of selected) ticket.plan_id = request.change.plan_id;
      const result = selected.map((t) => ({ ...t }));
      requests.set(request.requestId, result);
      if (request.change.plan_id === plan.id && loseResponse) {
        loseResponse = false;
        throw new Error("Committed result response lost");
      }
      if (request.change.plan_id === "P-original" && loseUndoResponse) {
        loseUndoResponse = false;
        throw new Error("Committed Undo result response lost");
      }
      return result;
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  await user.click(await screen.findByRole("button", { name: /^Atomic Plan/ }));
  await user.click(await screen.findByRole("button", { name: "Add tickets" }));
  const dialog = await screen.findByRole("dialog", {
    name: "Add tickets to Atomic Plan",
  });
  await user.type(within(dialog).getByRole("combobox"), "T-KQ");
  await user.click(
    await within(dialog).findByRole("option", { name: /T-KQ1/ }),
  );
  await user.click(within(dialog).getByRole("option", { name: /T-KQ2/ }));
  await user.click(within(dialog).getByRole("button", { name: "Add tickets" }));
  expect(await within(dialog).findByText(/Couldn't add tickets/)).toBeTruthy();
  expect(tickets.map((t) => t.plan_id)).toEqual([null, "P-original"]);
  expect(
    within(dialog).getByText("2 selected, 1 from another Plan."),
  ).toBeTruthy();
  failAdd = false;
  await user.click(within(dialog).getByRole("button", { name: "Add tickets" }));
  await within(dialog).findByText(/Couldn't add tickets/);
  expect(tickets.map((t) => t.plan_id)).toEqual([plan.id, plan.id]);
  expect(
    screen.getByRole("dialog", { name: "Add tickets to Atomic Plan" }),
  ).toBe(dialog);
  await user.click(within(dialog).getByRole("button", { name: "Retry" }));
  await screen.findByText("Added 2 tickets to Atomic Plan");
  const addCalls = bridge.invoke.mock.calls.filter(
    ([c]) => c === "bulk_change",
  );
  expect(addCalls).toHaveLength(3);
  expect(addCalls[0]?.[1]).toEqual(addCalls[1]?.[1]);
  expect(addCalls[1]?.[1]).toEqual(addCalls[2]?.[1]);
  expect(tickets.map((t) => t.plan_id)).toEqual([plan.id, plan.id]);
  await user.click(screen.getByRole("button", { name: "Undo" }));
  expect(
    await screen.findByText(/1 of 2 tickets confirmed restored/),
  ).toBeTruthy();
  expect(tickets.map((t) => t.plan_id)).toEqual([null, plan.id]);
  failUndo = false;
  await user.click(screen.getByRole("button", { name: "Retry" }));
  await vi.waitFor(() =>
    expect(tickets.map((t) => t.plan_id)).toEqual([null, "P-original"]),
  );
  await screen.findByText(/1 of 2 tickets confirmed restored/);
  await user.click(screen.getByRole("button", { name: "Retry" }));
  await vi.waitFor(() =>
    expect(screen.queryByText(/1 of 2 tickets confirmed restored/)).toBeNull(),
  );
  const undoCalls = bridge.invoke.mock.calls.filter(
    ([c, a]) =>
      c === "bulk_change" &&
      (a as { change: { plan_id: string | null } }).change.plan_id !== plan.id,
  );
  expect(undoCalls).toHaveLength(4);
  expect(undoCalls[1]?.[1]).toEqual(undoCalls[2]?.[1]);
  expect(undoCalls[2]?.[1]).toEqual(undoCalls[3]?.[1]);
  expect(bridge.invoke.mock.calls.some(([c]) => c === "set_plan")).toBe(false);
});

test("Document History and Attachment Cleanup return keyboard focus to their mounted menu triggers", async () => {
  const user = userEvent.setup();
  const doc = {
    id: "history-doc",
    title: "History reader",
    body: "Stable reader paragraph",
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  };
  const file = {
    id: "cleanup-file",
    display_name: "kept.txt",
    original_filename: "kept.txt",
    size_bytes: 5,
    kind: "local_snapshot",
    locator: "kept",
    added_at: doc.created_at,
  };
  mockFileViewReads((command: string, args) => {
    if (command === "recent_documents")
      return [{ id: doc.id, heading: doc.title }];
    if (command === "open_document" || command === "show_document") return doc;
    if (
      command === "document_tags" ||
      command === "record_versions" ||
      command === "attachment_cleanup_reviews"
    )
      return [];
    if (command === "document_version") return [doc.updated_at, false];
    if (command === "browse_attachments")
      return [attachmentBrowseFixture(file, "text")];
    return bridgeDefault(command, args);
  }, bridge.invoke);
  render(<App />);
  await user.click(await screen.findByRole("button", { name: "Documents" }));
  await user.click(await screen.findByRole("button", { name: doc.title }));
  const actions = await screen.findByRole("button", {
    name: "Document actions",
  });
  actions.focus();
  await user.keyboard("{Enter}");
  await user.click(await screen.findByRole("menuitem", { name: "History…" }));
  await screen.findByRole("dialog", { name: "History" });
  await user.keyboard("{Escape}");
  await vi.waitFor(() => expect(document.activeElement).toBe(actions));
  await openFiles();
  await user.click(screen.getByRole("radio", { name: "Recent" }));
  await screen.findByRole("button", { name: file.display_name });
  const more = screen.getByRole("button", { name: "More library actions" });
  more.focus();
  await user.keyboard("{Enter}");
  await user.click(
    await screen.findByRole("menuitem", { name: /^Clean up unused files…/ }),
  );
  const dialog = await screen.findByRole("dialog", {
    name: "Clean up unused files",
  });
  await user.click(
    within(dialog).getAllByRole("button", { name: "Close" })[0]!,
  );
  await vi.waitFor(() => expect(document.activeElement).toBe(more));
});

test("Document save failure keeps its draft and offers Retry beside floating edit controls", async () => {
  let stored = {
    id: "save-kept",
    title: "Kept reader",
    body: "Paragraph under edit",
    created_at: "2026-11-01T00:00:00Z",
    updated_at: "2026-11-01T00:00:00Z",
    trashed: false,
  };
  let fail = true;
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "recent_documents")
      return [{ id: stored.id, heading: stored.title }];
    if (command === "open_document" || command === "show_document")
      return stored;
    if (command === "document_tags") return [];
    if (command === "document_version") return [stored.updated_at, false];
    if (command === "save_document") {
      if (fail) throw new Error("Save unavailable");
      stored = { ...stored, title: (args as { title: string }).title };
      return stored;
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Documents" }));
  fireEvent.click(await screen.findByRole("button", { name: stored.title }));
  fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
  const title = screen.getByRole("textbox", { name: "Title" });
  fireEvent.change(title, { target: { value: "Retained title draft" } });
  const body = await screen.findByRole("textbox", {
    name: "Document rich text",
  });
  body.focus();
  expect(await screen.findByText(/Couldn't save the Document/)).toBeTruthy();
  expect(title).toHaveProperty("value", "Retained title draft");
  expect(body.textContent).toContain(stored.body);
  expect(document.activeElement).toBe(body);
  const feedback = screen.getByRole("alert");
  expect(feedback.closest(".floating-edit-position")).toBeTruthy();
  fireEvent.click(within(feedback).getByRole("button", { name: "Details" }));
  expect(await screen.findByText("Save unavailable")).toBeTruthy();
  fail = false;
  fireEvent.click(within(feedback).getByRole("button", { name: "Retry" }));
  await vi.waitFor(() =>
    expect(screen.queryByText(/Couldn't save the Document/)).toBeNull(),
  );
  await vi.waitFor(() =>
    expect(
      bridge.invoke.mock.calls.filter(([c]) => c === "save_document"),
    ).toHaveLength(2),
  );
  const requests = bridge.invoke.mock.calls.filter(
    ([c]) => c === "save_document",
  );
  expect(requests).toHaveLength(2);
  expect(requests[0]?.[1]).toEqual(requests[1]?.[1]);
});

test("Activity R focuses the single composer and failed posting retains its request and draft for Retry", async () => {
  const ticket = bulkTicket(1);
  let fail = true;
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return ticket;
    if (command === "add_activity_with_details") {
      if (fail) throw new Error("Post unavailable");
      return {
        id: "posted",
        ticket_id: ticket.id,
        brief: (args as { brief: string }).brief,
        reported_at: "2026-11-16T00:00:00Z",
        updated_at: "2026-11-16T00:00:00Z",
        editing_agent: null,
      };
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /First/ }));
  await screen.findByRole("button", { name: "Add ticket property" });
  fireEvent.keyDown(document.body, { key: "r" });
  const editor = await screen.findByRole("textbox", {
    name: "New update rich text",
  });
  await vi.waitFor(() => expect(document.activeElement).toBe(editor));
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  const source = screen.getByRole("textbox", { name: "New update source" });
  fireEvent.change(source, {
    target: { value: "Retry retained authored outcome" },
  });
  fireEvent.keyDown(source, { key: "Enter", ctrlKey: true });
  const error = await screen.findByRole("alert");
  expect(error.textContent).toContain("Couldn't post the update");
  expect(error.closest(".activity-composer-feedback")).toBeTruthy();
  expect(error.closest(".floating-edit-position")).toBeNull();
  expect(source).toHaveProperty("value", "Retry retained authored outcome");
  expect(screen.getAllByRole("button", { name: "Post update" })).toHaveLength(
    1,
  );
  fail = false;
  fireEvent.click(within(error).getByRole("button", { name: "Retry" }));
  await vi.waitFor(() =>
    expect(
      screen.queryByRole("textbox", { name: "New update source" }),
    ).toBeNull(),
  );
  const requests = bridge.invoke.mock.calls.filter(
    ([c]) => c === "add_activity_with_details",
  );
  expect(requests).toHaveLength(2);
  expect(requests[0]?.[1]).toEqual(requests[1]?.[1]);
});

test("Attachment Rename keeps the draft and identity through failure, keyboard retry and Escape", async () => {
  const user = userEvent.setup();
  let file = {
    id: "rename-owned",
    display_name: "before.txt",
    original_filename: "before.txt",
    size_bytes: 5,
    kind: "local_snapshot",
    locator: "fixture/before",
    added_at: "2026-11-16T00:00:00Z",
  };
  let fail = true;
  mockFileViewReads((command: string, args) => {
    if (command === "browse_attachments")
      return [attachmentBrowseFixture(file, "text")];
    if (command === "attachment_availability")
      return registeredFileAvailability(args, [file.id]);
    if (command === "attachment_preview")
      return {
        attachment: file,
        status: "unsupported",
        media_type: null,
        message: null,
        can_open: true,
        text_excerpt: { text: "Preview stays here", truncated: false },
        usage: { total: 0, legacy_drafts_pending: false, entries: [] },
      };
    if (command === "rename_attachment") {
      if (fail) throw new Error("Rename unavailable");
      file = {
        ...file,
        display_name: (args as { displayName: string }).displayName,
      };
      return file;
    }
    return bridgeDefault(command, args);
  }, bridge.invoke);
  render(<App />);
  await openFiles();
  await user.click(await screen.findByRole("radio", { name: "Recent" }));
  await user.click(
    await screen.findByRole("button", { name: file.display_name }),
  );
  async function openRename() {
    await user.keyboard("{ArrowDown}");
    const rename = await screen.findByRole("menuitem", { name: "Rename…" });
    rename.focus();
    await user.keyboard("{Enter}");
  }
  const moreActions = () =>
    screen.getByRole("button", { name: "More actions" });
  (await screen.findByRole("button", { name: "More actions" })).focus();
  await openRename();
  const input = await screen.findByRole("textbox", { name: "Display name" });
  await user.clear(input);
  await user.type(input, "retained.txt{Enter}");
  expect(await screen.findByText("Not renamed")).toBeTruthy();
  expect(input).toHaveProperty("value", "retained.txt");
  expect(screen.getByText("Preview stays here")).toBeTruthy();
  fail = false;
  input.focus();
  await user.keyboard("{Enter}");
  await screen.findByRole("heading", { name: "retained.txt" });
  const writes = bridge.invoke.mock.calls.filter(
    ([c]) => c === "rename_attachment",
  );
  expect(writes).toHaveLength(2);
  expect(writes[0]?.[1]).toEqual(writes[1]?.[1]);
  await vi.waitFor(() => expect(document.activeElement).toBe(moreActions()));
  await openRename();
  await user.type(
    await screen.findByRole("textbox", { name: "Display name" }),
    " abandoned",
  );
  await user.tab();
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("textbox", { name: "Display name" })).toBeNull();
  expect(screen.getByRole("heading", { name: "retained.txt" })).toBeTruthy();
  await vi.waitFor(() => expect(document.activeElement).toBe(moreActions()));
});

test("Ticket description uses the floating bar while update draft keeps its inline sheet composer and retains errors across field focus", async () => {
  const ticket = bulkTicket(1, {
    id: "shared-editor-bars",
    body: "Description beside an update draft",
  });
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "find_tickets") return [ticket];
    if (command === "show_ticket") return ticket;
    if (command === "add_activity_with_details")
      throw new Error("Draft post unavailable");
    return bridgeDefault(command, args);
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: /First/ }));
  await screen.findByRole("button", { name: "Add ticket property" });
  fireEvent.keyDown(document.body, { key: "r" });
  const update = await screen.findByRole("textbox", {
    name: "New update rich text",
  });
  await vi.waitFor(() => expect(document.activeElement).toBe(update));
  expect(screen.queryByRole("group", { name: "Edit controls" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  const source = await screen.findByRole("textbox", {
    name: "New update source",
  });
  fireEvent.change(source, {
    target: { value: "Retain this failed update draft" },
  });
  fireEvent.keyDown(source, { key: "Enter", ctrlKey: true });
  await screen.findByRole("alert");
  fireEvent.click(screen.getByRole("button", { name: "Use rich editor" }));
  fireEvent.click(screen.getByText(ticket.body));
  const description = await screen.findByRole("textbox", {
    name: "Description rich text",
  });
  description.focus();
  expect(screen.getAllByRole("group", { name: "Edit controls" })).toHaveLength(
    1,
  );
  expect(screen.getByRole("button", { name: "Done editing" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Post update" })).toBeTruthy();
  const alert = screen.getByRole("alert");
  expect(alert.textContent).toContain("Couldn't post the update");
  expect(alert.closest(".activity-composer-feedback")).toBeTruthy();
  expect(alert.closest(".floating-edit-position")).toBeNull();
  await act(
    async () =>
      new Promise<void>((resolve) => requestAnimationFrame(() => resolve())),
  );
  screen.getByRole("textbox", { name: "New update rich text" }).focus();
  expect(screen.getByRole("button", { name: "Post update" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Done editing" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Done editing" }));
  await vi.waitFor(() =>
    expect(screen.queryByRole("button", { name: "Done editing" })).toBeNull(),
  );
  expect(screen.getByRole("button", { name: "Post update" })).toBeTruthy();
  expect(
    screen.getByRole("alert").closest(".activity-composer-feedback"),
  ).toBeTruthy();
  expect(
    screen.getAllByRole("button", { name: "Edit Markdown source" }),
  ).toHaveLength(1);
});

test.each(["tickets", "Documents"])(
  "palette keeps matching results and keyboard recovery when %s lookup fails",
  async (source) => {
    const user = userEvent.setup();
    let failed = true;
    const query = source === "tickets" ? "Settings" : "Docs style guide";
    const doc = {
      id: "style-guide",
      heading: query,
      updated_at: "2026-11-16T00:00:00Z",
    };
    bridge.invoke.mockImplementation((command: string, args) => {
      if (command === "search_tickets" && source === "tickets" && failed)
        throw new Error("private ticket lookup cause");
      if (command === "search_documents" && source === "Documents" && failed)
        throw new Error("private document lookup cause");
      if (command === "search_tickets" && source === "tickets")
        return [bulkTicket(9, { title: "Settings recovery ticket" })];
      if (command === "recent_documents")
        return source === "Documents" ? [doc] : [];
      if (command === "search_documents")
        return source === "Documents" ? [doc] : [];
      return bridgeDefault(command, args);
    });
    render(<App />);
    await screen.findByRole("button", { name: /^All tickets/ });
    fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
    const input = await screen.findByRole("combobox", {
      name: "Search tickets and destinations",
    });
    await user.type(input, query);
    const result = await screen.findByRole("option", {
      name: source === "tickets" ? /^Settings/ : new RegExp(query),
    });
    const failure = await screen.findByRole("alert");
    expect(failure.textContent).toContain(
      source === "tickets"
        ? "Couldn't search tickets"
        : "Couldn't search Documents",
    );
    expect(screen.queryByText("No tickets or destinations found.")).toBeNull();
    expect(failure.textContent).not.toContain("private");
    expect(document.activeElement).toBe(input);
    const selected = result.getAttribute("aria-selected");
    const retry = within(failure).getByRole("button", { name: "Retry" });
    retry.focus();
    failed = false;
    await user.keyboard("{Enter}");
    await vi.waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(input).toHaveProperty("value", query);
    expect(document.activeElement).toBe(input);
    expect(
      screen
        .getByRole("option", {
          name: source === "tickets" ? /^Settings/ : new RegExp(query),
        })
        .getAttribute("aria-selected"),
    ).toBe(selected);
    expect(screen.getByRole("dialog", { name: "Go anywhere" })).toBeTruthy();
  },
);

test("bulk selection exposes actions and offers only active Project destinations", async () => {
  await renderBulk({
    find_tickets: () => [bulkTicket(1)],
    list_projects: () => [
      { id: "current", name: "Current Project", path: "", paths: [] },
      { id: "old", name: "Old Project", path: "", paths: [], archived: true },
    ],
  });
  fireEvent.click(screen.getByRole("checkbox", { name: "Select T-KQ1" }));
  const bar = screen.getByRole("region", { name: "Bulk edit" });
  for (const name of [
    "Status of selected tickets",
    "Project of selected tickets",
    "Plan of selected tickets",
    "Tags of selected tickets",
    "More selected ticket actions",
    "Clear selection",
  ])
    expect(within(bar).getByRole("button", { name })).toBeTruthy();
  openMenu("More selected ticket actions");
  expect(screen.getByRole("menuitem", { name: "No project" })).toBeTruthy();
  expect(
    screen.getByRole("menuitem", { name: "Remove from Plan" }),
  ).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  openMenu("Project of selected tickets");
  expect(
    screen.getAllByRole("menuitem").map((item) => item.textContent),
  ).toEqual(["Current Project", "No project"]);
});

test("workspace failure defers the band while editing, recovers through its header notice and retains a vacated slot until navigation", async () => {
  const tickets = paletteTickets();
  let savedTicket = tickets[1]!;
  const draftTitle = "Keep my draft";
  const change = [
    "change_ticket",
    {
      reference: savedTicket.reference,
      patch: { title: draftTitle, expected_title: savedTicket.title },
    },
  ];
  const titleWrites = () =>
    bridge.invoke.mock.calls.filter(([command]) => command === "change_ticket");
  let locked = true;
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "find_tickets") return [tickets[0], savedTicket];
    if (command === "show_ticket") return savedTicket;
    if (command === "change_ticket") {
      if (locked)
        throw { code: "workspace_locked", message: "private lock cause" };
      savedTicket = { ...savedTicket, ...args.patch };
      return savedTicket;
    }
    return bridgeDefault(command, args);
  });
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: /Focused Ticket/ }),
  );
  const title = await screen.findByRole("textbox", { name: "Title" });
  const main = screen.getByRole("main");
  fireEvent.pointerEnter(main);
  title.focus();
  fireEvent.change(title, { target: { value: draftTitle } });
  const message =
    "Another ticketd operation is using this workspace. Changes can't be saved right now.";
  const [notice] = await screen.findAllByRole("button", { name: message });
  expect(titleWrites()).toEqual([change]);
  expect(title).toHaveProperty("value", draftTitle);
  expect(title).toHaveProperty("disabled", true);
  expect(within(main).getByText("Pending save")).toBeTruthy();
  expect(within(main).queryByRole("button", { name: "Retry" })).toBeNull();
  expect(document.querySelector(".workspace-band-slot")).toBeNull();
  // The disabled field's automatic loss of focus must not commit a reflow.
  fireEvent.focusIn(document.body);
  expect(document.querySelector(".workspace-band-slot")).toBeNull();
  expect(notice).toBeTruthy();
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  const paletteInput = await screen.findByRole("combobox", {
    name: "Search tickets and destinations",
  });
  fireEvent.change(paletteInput, { target: { value: "workspace notice" } });
  fireEvent.click(
    await screen.findByRole("option", { name: "Review workspace notice" }),
  );
  const popup = await screen.findByRole("dialog", { name: "Workspace notice" });
  fireEvent.click(within(popup).getByRole("button", { name: "Details" }));
  const details = await screen.findByRole("dialog", {
    name: "Failure details",
  });
  expect(details.textContent).toContain("private lock cause");
  fireEvent.keyDown(details, { key: "Escape" });
  locked = false;
  const callsBeforeRetry = bridge.invoke.mock.calls.length;
  fireEvent.click(within(popup).getByRole("button", { name: "Retry" }));
  await vi.waitFor(() =>
    expect(screen.queryByRole("button", { name: message })).toBeNull(),
  );
  await within(main).findByText("Title saved");
  expect(title).toHaveProperty("value", draftTitle);
  expect(title).toHaveProperty("disabled", false);
  expect(titleWrites()).toEqual([change, change]);
  const recoveryCommands = bridge.invoke.mock.calls
    .slice(callsBeforeRetry)
    .map(([command]) => command);
  expect(recoveryCommands).toContain("sidebar_counts");
  expect(recoveryCommands.indexOf("sidebar_counts")).toBeLessThan(
    recoveryCommands.indexOf("change_ticket"),
  );
  expect(document.querySelector(".workspace-band-slot")).toBeNull();
  // A later failure settles at navigation, then successful Retry clears its wording immediately.
  act(() => reportWorkspaceFailure("workspace_locked", "later lock cause"));
  fireEvent.click(screen.getByRole("button", { name: "Documents" }));
  await screen.findByRole("heading", { name: "Documents" });
  const slot = document.querySelector(".workspace-band-slot")!;
  expect(slot.textContent).toContain(message);
  fireEvent.pointerEnter(main);
  const retry = within(slot as HTMLElement).getByRole("button", {
    name: "Retry",
  });
  retry.focus();
  fireEvent.keyDown(retry, { key: "Enter" });
  fireEvent.click(retry);
  await vi.waitFor(() => expect(slot.textContent).toBe(""));
  expect(document.querySelector(".workspace-band-slot")).toBe(slot);
  fireEvent.click(screen.getByRole("button", { name: /^All tickets/ }));
  await waitFor(() =>
    expect(document.querySelector(".workspace-band-slot")).toBeNull(),
  );
});

test("deferred workspace notices share a pending protected Retry across pane headers", async ({
  onTestFinished,
}) => {
  // The counts spy measures Retry calls. Background refreshes also read counts.
  const token = vi.spyOn(bridge.token, "next").mockReturnValue(0);
  onTestFinished(() => token.mockRestore());
  const tickets = paletteTickets();
  bridge.invoke.mockImplementation((command: string, args) =>
    command === "find_tickets"
      ? tickets
      : command === "show_ticket"
        ? tickets[1]
        : bridgeDefault(command, args),
  );
  render(<App />);
  fireEvent.click(
    await screen.findByRole("button", { name: /Focused Ticket/ }),
  );
  const title = await screen.findByRole("textbox", { name: "Title" });
  fireEvent.pointerEnter(screen.getByRole("main"));
  title.focus();
  act(() => reportWorkspaceFailure("workspace_read_only", "read-only cause"));
  const label = "This workspace is read-only. Changes can't be saved.";
  const notices = screen.getAllByRole("button", { name: label });
  let finish: ((value: unknown) => void) | undefined;
  let checks = 0;
  bridge.invoke.mockImplementation((command: string, args) => {
    if (command === "find_tickets") return tickets;
    if (command === "show_ticket") return tickets[1];
    if (command === "sidebar_counts")
      return new Promise((resolve) => {
        checks += 1;
        finish = resolve;
      });
    return bridgeDefault(command, args);
  });
  fireEvent.click(notices[0]!);
  let popup = await screen.findByRole("dialog", { name: "Workspace notice" });
  fireEvent.click(within(popup).getByRole("button", { name: "Retry" }));
  await vi.waitFor(() => expect(checks).toBe(1));
  fireEvent.keyDown(popup, { key: "Escape" });
  fireEvent.click(notices[1]!);
  popup = await screen.findByRole("dialog", { name: "Workspace notice" });
  fireEvent.click(within(popup).getByRole("button", { name: "Retry" }));
  await act(async () => {});
  expect(checks).toBe(1);
  await act(async () => finish?.(bridgeDefault("sidebar_counts")));
  expect(screen.queryByRole("button", { name: label })).toBeNull();
  expect(document.querySelector(".workspace-band-slot")).toBeNull();
});
