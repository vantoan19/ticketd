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
import { useState } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { SyncStatusContext } from "@/features/sync/sync-status";
import { SettingsNav } from "@/features/settings/SettingsNav";
import { SettingsView } from "@/features/settings/SettingsView";
import { SettingsStateProvider } from "@/features/settings/settings-state";
import type { SettingsPageId } from "@/features/settings/settings-sections";
import { SetupActionsContext } from "@/features/setup/setup-actions";
import { agentSkillsClient, type AgentSkill } from "@/lib/api/agent-skills";
import { TestReads } from "@/lib/workspace-reads/testing";
import { client } from "@/lib/api/client";
import { cliClient, type CliStatus } from "@/lib/api/cli";
import { notificationClient } from "@/lib/api/notifications";
import {
  getGithubReadiness,
  getGithubRepositories,
  type GithubIntegration,
} from "@/lib/api/github";
import { sourcesClient } from "@/lib/api/sources";
import { workspaceClient } from "@/lib/api/workspace";
import { resetNotificationPermission } from "@/lib/notification-permission";
import { loadPreferences } from "@/lib/preferences";
import { WorkspaceChangeProvider } from "@/lib/workspace-change";
import type { SyncStatus } from "@/lib/sync-api";
import { githubSource, githubIntegration } from "@/test/source-fixtures";

vi.mock("@/lib/api/github", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api/github")>()),
  getGithubRepositories: vi.fn(),
  getGithubReadiness: vi.fn(),
}));

function mockGithub(integration: GithubIntegration) {
  vi.mocked(getGithubRepositories).mockResolvedValue({
    id: integration.id,
    repositories: integration.repositories,
    project_sites_without_rules: integration.project_sites_without_rules,
    has_tracked_tickets: integration.has_tracked_tickets,
  });
  vi.mocked(getGithubReadiness).mockResolvedValue({
    hosts: integration.hosts,
    migration_notices: integration.migration_notices,
  });
}

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn().mockResolvedValue(104857600),
}));
vi.mock("@/lib/api/workspace", () => ({
  workspaceClient: { info: vi.fn(), openLink: vi.fn() },
}));
vi.mock("@/lib/api/cli", () => ({
  cliClient: { check: vi.fn(), install: vi.fn(), installInUserBin: vi.fn() },
}));
vi.mock("@/lib/api/agent-skills", () => ({
  agentSkillsClient: { list: vi.fn(), install: vi.fn() },
}));
vi.mock("@/lib/api/notifications", () => ({
  notificationClient: {
    permission: vi.fn(),
    ask: vi.fn(),
    openSettings: vi.fn(),
    notify: vi.fn(),
  },
}));
vi.mock("@/lib/api/client", () => ({
  client: {
    firstAgentUpdate: vi.fn(),
    findTicketRows: vi.fn(),
    exportWorkspace: vi.fn(),
  },
}));
vi.mock("@/lib/api/sources", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api/sources")>()),
  sourcesClient: {
    list: vi.fn(),
    checkConnection: vi.fn(),
    configurationSummary: vi.fn(),
    repositoryRoutes: vi.fn().mockResolvedValue([]),
    options: vi.fn(),
    preview: vi.fn(),
    save: vi.fn(),
  },
}));

const withCommand: CliStatus = {
  found: true,
  on_path: true,
  path: "/usr/local/bin/ticketd",
  version: "0.2.0",
  version_matches: true,
  workspace_path: "/w",
  workspace_matches: true,
  app_version: "0.2.0",
  app_workspace_path: "/w",
  suggested_directory: "/usr/local/bin",
  bundled: { platform: "macos", installed: true, in_the_way: null },
};
const noCommand: CliStatus = {
  ...withCommand,
  found: false,
  on_path: false,
  path: null,
  version: null,
  version_matches: null,
  workspace_path: null,
  workspace_matches: null,
  bundled: { platform: "macos", installed: false, in_the_way: null },
};
const skill = (
  id: string,
  name: string,
  state: AgentSkill["state"],
): AgentSkill => ({
  id,
  name,
  path: `~/.${id}/skills/ticketd`,
  detected: true,
  state,
  error: null,
});
const skillsReady = [
  skill("claude-code", "Claude Code", "installed"),
  skill("codex", "Codex", "installed"),
];
const skillsMissing = [
  skill("claude-code", "Claude Code", "not_installed"),
  skill("codex", "Codex", "not_installed"),
];
const agentUpdate = {
  reference: "T-KQ27",
  editing_agent: "codex",
  reported_at: "2026-11-25T10:00:00Z",
};
const synced = {
  connection: "connected",
  provider: "google_drive",
} as SyncStatus;
const allowed = { state: "allowed", reported: true, settings: true } as const;

/** Settings as the app mounts it, with the sync status the shell would hold. */
function Settings({
  initial = "setup",
  sync = null,
  revision = 0,
}: {
  initial?: SettingsPageId;
  sync?: SyncStatus | null;
  revision?: number;
}) {
  const [selected, setSelected] = useState<SettingsPageId>(initial);
  return (
    <TestReads>
      <WorkspaceChangeProvider value={revision}>
        <SyncStatusContext.Provider
          value={{
            status: sync,
            apply: () => {},
            refresh: () => Promise.reject(new Error("unused")),
            openSettings: () => {},
            openReview: () => {},
          }}
        >
          <SettingsStateProvider onOpenPage={setSelected}>
            <SettingsNav
              selected={selected}
              onSelect={setSelected}
              onBack={() => {}}
            />
            <SettingsView
              selected={selected}
              onSelect={setSelected}
              onRestore={async () => {}}
            />
          </SettingsStateProvider>
        </SyncStatusContext.Provider>
      </WorkspaceChangeProvider>
    </TestReads>
  );
}

beforeEach(() => {
  resetNotificationPermission();
  vi.mocked(cliClient.check).mockResolvedValue(withCommand);
  vi.mocked(agentSkillsClient.list).mockResolvedValue(skillsReady);
  vi.mocked(client.firstAgentUpdate).mockResolvedValue(null);
  vi.mocked(client.findTicketRows).mockResolvedValue([
    { reference: "T-KQ27" },
  ] as never);
  vi.mocked(sourcesClient.list).mockResolvedValue([]);
  mockGithub({
    ...githubIntegration("not_signed_in"),
    repositories: [],
  });
  vi.mocked(notificationClient.permission).mockResolvedValue({
    state: "not_asked",
    reported: true,
    settings: true,
  });
  vi.mocked(workspaceClient.openLink).mockResolvedValue(undefined);
});

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.clearAllMocks();
});

const nav = () => screen.getByRole("complementary", { name: "Settings" });
const setupRow = () => within(nav()).queryByRole("button", { name: /^Set up/ });
const step = (title: RegExp | string) =>
  screen
    .getByText(title, { selector: ".font-medium" })
    .closest("[data-slot=step]") as HTMLElement;
const settle = () => act(async () => {});

test("every step ticks from what is true on this computer, and the row counts them", async () => {
  vi.mocked(client.firstAgentUpdate).mockResolvedValue(agentUpdate);
  vi.mocked(sourcesClient.list).mockResolvedValue([githubSource]);
  mockGithub(githubIntegration());
  vi.mocked(notificationClient.permission).mockResolvedValue(allowed);
  render(<Settings sync={synced} />);
  await settle();
  const steps = screen
    .getAllByRole("listitem")
    .filter((item) => item.getAttribute("data-slot") === "step");
  expect(steps.map((item) => item.getAttribute("data-state"))).toEqual([
    "done",
    "done",
    "done",
    "done",
    "done",
  ]);
  expect(step("Agents can use ticketd").textContent).toContain(
    "Claude Code and Codex have the ticketd command and skill.",
  );
  expect(step("An agent has picked up a ticket").textContent).toMatch(
    /Codex updated T-KQ27 on /,
  );
  expect(step(/^Bring in GitHub or Linear issues/).textContent).toContain(
    "GitHub, through your gh login.",
  );
  expect(step(/^Keep it on your other computers/).textContent).toContain(
    "Synced through Google Drive.",
  );
  expect(step(/^Get notified/).textContent).toContain(
    "Notifications are allowed.",
  );
  expect(setupRow()?.textContent).toBe("Set up ticketd 5 of 5");
  expect(screen.queryByRole("button", { name: "Hide checklist" })).toBeNull();
});

test("the finished line opens the repository and the maintainer's Ko-fi profile", async () => {
  vi.mocked(client.firstAgentUpdate).mockResolvedValue(agentUpdate);
  vi.mocked(sourcesClient.list).mockResolvedValue([githubSource]);
  mockGithub(githubIntegration());
  vi.mocked(notificationClient.permission).mockResolvedValue(allowed);
  render(<Settings sync={synced} />);
  await settle();
  expect(screen.getByText(/ticketd is free and open source/).textContent).toBe(
    "ticketd is free and open source. If it helps you, Star on GitHub or Buy me a coffee.",
  );
  fireEvent.click(screen.getByRole("link", { name: "Star on GitHub" }));
  expect(workspaceClient.openLink).toHaveBeenCalledWith(
    "https://github.com/vantoan19/ticketd",
  );
  fireEvent.click(screen.getByRole("link", { name: "Buy me a coffee" }));
  expect(workspaceClient.openLink).toHaveBeenLastCalledWith(
    "https://ko-fi.com/vantoan19",
  );
});

test("step 2 names the newest Ready ticket in a prompt to copy, once agents can use ticketd", async () => {
  render(<Settings />);
  await settle();
  const second = step("An agent has picked up a ticket");
  expect(second.getAttribute("data-state")).toBe("current");
  expect(second.textContent).toContain(
    "Paste this into Claude Code or Codex, then wait for its first update.",
  );
  expect(
    within(second).getByText(
      "Use ticketd to pick up T-KQ27, then post an update on it.",
    ),
  ).toBeTruthy();
  expect(
    within(second).getByRole("button", { name: "Copy the prompt" }),
  ).toBeTruthy();
  expect(client.findTicketRows).toHaveBeenCalledWith(
    expect.objectContaining({
      availability: "Ready",
      order: "Newest",
      limit: 1,
    }),
  );
  expect(setupRow()?.textContent).toBe("Set up ticketd 1 of 5");
});

test("with no ticket yet, step 2 offers New ticket, and Start a Chat", async () => {
  vi.mocked(client.findTicketRows).mockResolvedValue([]);
  const newTicket = vi.fn();
  const startChat = vi.fn();
  render(
    <SetupActionsContext.Provider
      value={{ newTicket, startChat, newTicketDisabledReason: null }}
    >
      <Settings />
    </SetupActionsContext.Provider>,
  );
  await settle();
  const second = step("An agent has picked up a ticket");
  expect(
    within(second).queryByRole("button", { name: "Copy the prompt" }),
  ).toBeNull();
  fireEvent.click(within(second).getByRole("button", { name: "New ticket" }));
  expect(newTicket).toHaveBeenCalledWith(expect.any(HTMLButtonElement));
  fireEvent.click(within(second).getByRole("button", { name: "Start a Chat" }));
  expect(startChat).toHaveBeenCalledTimes(1);
});

test("a Ready ticket created while step 2 is open replaces New ticket with the prompt", async () => {
  vi.mocked(client.findTicketRows).mockResolvedValue([]);
  const { rerender } = render(<Settings revision={0} />);
  await settle();
  const second = () => step("An agent has picked up a ticket");
  expect(
    within(second()).queryByRole("button", { name: "Copy the prompt" }),
  ).toBeNull();
  vi.mocked(client.findTicketRows).mockResolvedValue([
    { reference: "T-KQ28" },
  ] as never);
  rerender(<Settings revision={1} />);
  await settle();
  expect(
    within(second()).getByText(
      "Use ticketd to pick up T-KQ28, then post an update on it.",
    ),
  ).toBeTruthy();
});

test("step 2 ticks on the first update an agent writes, while Settings is open", async () => {
  const { rerender } = render(<Settings revision={0} />);
  await settle();
  expect(
    step("An agent has picked up a ticket").getAttribute("data-state"),
  ).toBe("current");
  vi.mocked(client.firstAgentUpdate).mockResolvedValue(agentUpdate);
  rerender(<Settings revision={1} />);
  await settle();
  expect(
    step("An agent has picked up a ticket").getAttribute("data-state"),
  ).toBe("done");
  expect(setupRow()?.textContent).toBe("Set up ticketd 2 of 5");
});

test("step 1 never ticks while the command is missing, though the skills are there", async () => {
  vi.mocked(cliClient.check).mockResolvedValue(noCommand);
  render(<Settings />);
  await settle();
  const first = step("Agents can use ticketd");
  expect(first.getAttribute("data-state")).toBe("current");
  expect(first.textContent).toContain(
    "Found Claude Code and Codex. Installs the command; your Mac asks for your password once.",
  );
});

test("one button installs the command and every skill, and the password is asked once", async () => {
  const order: string[] = [];
  let status = noCommand;
  let skills = skillsMissing;
  vi.mocked(cliClient.check).mockImplementation(async () => status);
  vi.mocked(agentSkillsClient.list).mockImplementation(async () => skills);
  vi.mocked(cliClient.install).mockImplementation(async () => {
    order.push("command");
    status = withCommand;
    return {
      outcome: "installed",
      directory: "/usr/local/bin",
      next_step: null,
    };
  });
  vi.mocked(agentSkillsClient.install).mockImplementation(async (agent) => {
    order.push(agent);
    skills = skillsReady;
    return { backup: null };
  });
  render(<Settings />);
  await settle();
  const first = step("Agents can use ticketd");
  expect(first.textContent).toContain(
    "Installs the command and their skills; your Mac asks for your password once.",
  );
  fireEvent.click(
    within(first).getByRole("button", {
      name: "Install for Claude Code and Codex",
    }),
  );
  await waitFor(() =>
    expect(step("Agents can use ticketd").getAttribute("data-state")).toBe(
      "done",
    ),
  );
  expect(order).toEqual(["command", "claude-code", "codex"]);
  expect(cliClient.install).toHaveBeenCalledTimes(1);
  expect(cliClient.install).toHaveBeenCalledWith(null);
  // The check after the install re-reads PATH.
  expect(cliClient.check).toHaveBeenLastCalledWith(true);
  expect(setupRow()?.textContent).toBe("Set up ticketd 1 of 5");
});

test("a declined password changes nothing, and offers the folder that needs none", async () => {
  vi.mocked(cliClient.check).mockResolvedValue(noCommand);
  vi.mocked(agentSkillsClient.list).mockResolvedValue(skillsMissing);
  vi.mocked(cliClient.install).mockResolvedValue({
    outcome: "declined",
    directory: "/Users/mira/.local/bin",
    next_step: null,
  });
  vi.mocked(cliClient.installInUserBin).mockResolvedValue({
    outcome: "installed",
    directory: "/Users/mira/.local/bin",
    next_step: "add_to_path",
  });
  vi.mocked(agentSkillsClient.install).mockResolvedValue({ backup: null });
  render(<Settings />);
  await settle();
  fireEvent.click(
    screen.getByRole("button", { name: "Install for Claude Code and Codex" }),
  );
  const instead = await screen.findByRole("button", {
    name: "Use ~/.local/bin instead",
  });
  expect(step("Agents can use ticketd").textContent).toContain(
    "Nothing changed. A link in your own folder needs no password.",
  );
  expect(agentSkillsClient.install).not.toHaveBeenCalled();
  fireEvent.click(instead);
  await waitFor(() =>
    expect(agentSkillsClient.install).toHaveBeenCalledTimes(2),
  );
  expect(cliClient.installInUserBin).toHaveBeenCalledTimes(1);
  expect(cliClient.install).toHaveBeenCalledTimes(1);
});

test("a skill that fails to install is reported, and the others still install", async () => {
  vi.mocked(cliClient.check).mockResolvedValue(withCommand);
  vi.mocked(agentSkillsClient.list).mockResolvedValue(skillsMissing);
  vi.mocked(agentSkillsClient.install).mockImplementation(async (agent) => {
    if (agent === "claude-code") throw new Error("permission denied");
    return { backup: null };
  });
  render(<Settings />);
  await settle();
  fireEvent.click(
    screen.getByRole("button", { name: "Install for Claude Code and Codex" }),
  );
  await waitFor(() =>
    expect(agentSkillsClient.install).toHaveBeenCalledTimes(2),
  );
  expect(cliClient.install).not.toHaveBeenCalled();
  expect(
    await within(step("Agents can use ticketd")).findByText(
      /install the skill for Claude Code/i,
    ),
  ).toBeTruthy();
});

test("a failed skill can be retried while the setup readings still show completed work as pending", async () => {
  vi.mocked(cliClient.check).mockResolvedValue(noCommand);
  vi.mocked(agentSkillsClient.list).mockResolvedValue(skillsMissing);
  vi.mocked(cliClient.install).mockResolvedValue({
    outcome: "installed",
    directory: "/usr/local/bin",
    next_step: null,
  });
  let codexFailed = false;
  vi.mocked(agentSkillsClient.install).mockImplementation(async (agent) => {
    if (agent === "codex" && !codexFailed) {
      codexFailed = true;
      throw new Error("The folder is temporarily unavailable");
    }
    return { backup: null };
  });
  render(<Settings />);
  await settle();
  fireEvent.click(
    screen.getByRole("button", { name: "Install for Claude Code and Codex" }),
  );
  const failure = await screen.findByRole("alert");
  expect(failure.textContent).toContain("install the skill for Codex");
  vi.mocked(cliClient.check).mockResolvedValue(withCommand);
  vi.mocked(agentSkillsClient.list).mockResolvedValue(skillsReady);
  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(step("Agents can use ticketd").getAttribute("data-state")).toBe(
      "done",
    ),
  );
  cleanup();
  render(<Settings />);
  await settle();
  expect(step("Agents can use ticketd").getAttribute("data-state")).toBe(
    "done",
  );
  expect(cliClient.install).toHaveBeenCalledTimes(1);
  expect(vi.mocked(agentSkillsClient.install).mock.calls).toEqual([
    ["claude-code", false],
    ["codex", false],
    ["codex", false],
  ]);
});

test.each(["installed", "edited"] as const)(
  "a failed skill that now reads as %s keeps its explanation without a Retry",
  async (state) => {
    let failed = false;
    vi.mocked(agentSkillsClient.list).mockImplementation(async () =>
      failed
        ? skillsMissing.map((agent) =>
            agent.id === "claude-code" ? { ...agent, state } : agent,
          )
        : skillsMissing,
    );
    vi.mocked(agentSkillsClient.install).mockImplementation(async (agent) => {
      if (agent === "codex") failed = true;
      throw new Error("The skill write could not be confirmed");
    });
    render(<Settings />);
    await settle();
    fireEvent.click(
      screen.getByRole("button", { name: "Install for Claude Code and Codex" }),
    );
    await screen.findByRole("button", { name: "Install for Codex" });
    const alerts = screen.getAllByRole("alert");
    const claude = alerts.find((alert) =>
      alert.textContent?.includes("Claude Code"),
    );
    const codex = alerts.find((alert) => alert.textContent?.includes("Codex"));
    expect(claude).toBeDefined();
    expect(codex).toBeDefined();
    expect(within(claude!).queryByRole("button", { name: "Retry" })).toBeNull();
    expect(within(codex!).getByRole("button", { name: "Retry" })).toBeTruthy();
  },
);

test("a step un-ticks before the checklist is finished when its state breaks", async () => {
  render(<Settings />);
  await settle();
  expect(step("Agents can use ticketd").getAttribute("data-state")).toBe(
    "done",
  );
  vi.mocked(cliClient.check).mockResolvedValue(noCommand);
  act(() => {
    window.dispatchEvent(new Event("focus"));
  });
  await settle();
  expect(step("Agents can use ticketd").getAttribute("data-state")).toBe(
    "current",
  );
  expect(setupRow()?.textContent).toBe("Set up ticketd 0 of 5");
});

test("step 5 asks for notifications here, once, and ticks", async () => {
  vi.mocked(client.firstAgentUpdate).mockResolvedValue(agentUpdate);
  vi.mocked(notificationClient.ask).mockResolvedValue(allowed);
  render(<Settings />);
  await settle();
  const last = step(/^Get notified/);
  // Only optional steps remain: their buttons are outline, not ghost.
  const button = within(last).getByRole("button", {
    name: "Allow notifications",
  });
  expect(button.getAttribute("data-variant")).toBe("outline");
  fireEvent.click(button);
  await waitFor(() =>
    expect(step(/^Get notified/).getAttribute("data-state")).toBe("done"),
  );
  expect(notificationClient.ask).toHaveBeenCalledTimes(1);
});

test("optional buttons are ghost while a required step waits, and each opens its page", async () => {
  vi.mocked(cliClient.check).mockResolvedValue(noCommand);
  render(<Settings />);
  await settle();
  const source = within(step(/^Bring in/)).getByRole("button", {
    name: "Add a source",
  });
  expect(source.getAttribute("data-variant")).toBe("ghost");
  fireEvent.click(source);
  expect(
    await screen.findByRole("heading", { level: 1, name: "Ticket sources" }),
  ).toBeTruthy();
});

test("an optional step's mark is tied to its title's last word, so a wrapped title never strands it", async () => {
  vi.mocked(cliClient.check).mockResolvedValue(noCommand);
  render(<Settings />);
  await settle();
  const title = step(/^Get notified/).querySelector(".font-medium");
  expect(title?.textContent).toMatch(/needs you\u00a0·\u00a0optional$/);
});

test("Set up sync opens Workspace sync", async () => {
  vi.mocked(workspaceClient.info).mockResolvedValue({
    path: "/w/workspace.sqlite3",
    tickets: 1,
    projects: 0,
    active_plans: 0,
    documents: 0,
    size_bytes: 10,
    format_version: 20,
  });
  render(
    <Settings
      sync={
        { connection: "not_connected", provider: "google_drive" } as SyncStatus
      }
    />,
  );
  await settle();
  fireEvent.click(
    within(step(/^Keep it on your other computers/)).getByRole("button", {
      name: "Set up sync",
    }),
  );
  expect(
    await screen.findByRole("heading", { level: 1, name: "Workspace sync" }),
  ).toBeTruthy();
});

test("Hide checklist removes the row, and Search still finds the page", async () => {
  render(<Settings />);
  await settle();
  expect(setupRow()).not.toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Hide checklist" }));
  // The row stays under the person's eyes, so the sidebar does not jump; the
  // choice is kept, and the row is gone when Settings opens again.
  expect(setupRow()).not.toBeNull();
  expect(loadPreferences().setupHidden).toBe(true);
  // The page stays, without the button that hid it.
  expect(
    screen.getByRole("heading", { level: 1, name: "Set up ticketd" }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Hide checklist" })).toBeNull();
  for (const query of ["set up", "checklist", "onboarding"]) {
    fireEvent.change(
      screen.getByRole("searchbox", { name: "Search settings" }),
      { target: { value: query } },
    );
    expect(
      await screen.findByRole("link", { name: /^Set up ticketd/ }),
    ).toBeTruthy();
  }
  // Choosing the result opens the page again.
  fireEvent.click(screen.getByRole("link", { name: /^Set up ticketd/ }));
  expect(
    await screen.findByRole("heading", { level: 1, name: "Set up ticketd" }),
  ).toBeTruthy();
});

test("a hidden checklist's row is gone the next time Settings opens", async () => {
  const first = render(<Settings />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Hide checklist" }));
  first.unmount();
  render(<Settings initial="appearance" />);
  await settle();
  expect(setupRow()).toBeNull();
});

test("once every step ticked, the row stays until Settings is closed and then leaves for good", async () => {
  vi.mocked(client.firstAgentUpdate).mockResolvedValue(agentUpdate);
  vi.mocked(sourcesClient.list).mockResolvedValue([githubSource]);
  mockGithub(githubIntegration());
  vi.mocked(notificationClient.permission).mockResolvedValue(allowed);
  const first = render(<Settings sync={synced} />);
  await settle();
  expect(loadPreferences().setupFinished).toBe(true);
  // Still there under the person's eyes.
  expect(setupRow()?.textContent).toBe("Set up ticketd 5 of 5");
  first.unmount();
  // Settings opened again: finished before it opened, so no row.
  render(<Settings sync={synced} initial="appearance" />);
  await settle();
  expect(setupRow()).toBeNull();
});

test("after finishing, a broken step goes to the pages that need it and never brings the row back", async () => {
  vi.mocked(client.firstAgentUpdate).mockResolvedValue(agentUpdate);
  vi.mocked(sourcesClient.list).mockResolvedValue([githubSource]);
  mockGithub(githubIntegration());
  vi.mocked(notificationClient.permission).mockResolvedValue(allowed);
  const first = render(<Settings sync={synced} />);
  await settle();
  first.unmount();
  vi.mocked(cliClient.check).mockResolvedValue(noCommand);
  render(<Settings sync={synced} initial="appearance" />);
  await settle();
  expect(setupRow()).toBeNull();
  expect(loadPreferences().setupFinished).toBe(true);
});

test("step 1 shows the AgentChain illustration and a concise Install button with its full accessible name", async () => {
  vi.mocked(cliClient.check).mockResolvedValue(noCommand);
  vi.mocked(agentSkillsClient.list).mockResolvedValue(skillsMissing);
  let finishInstall!: () => void;
  vi.mocked(cliClient.install).mockImplementation(
    () =>
      new Promise((resolve) => {
        finishInstall = () =>
          resolve({
            outcome: "installed",
            directory: "/usr/local/bin",
            next_step: null,
          });
      }),
  );
  vi.mocked(agentSkillsClient.install).mockResolvedValue({ backup: null });
  render(<Settings />);
  await settle();

  const first = step("Agents can use ticketd");
  const chain = first.querySelector<HTMLElement>('[data-picture="chain"]');
  expect(chain).not.toBeNull();
  expect(chain?.getAttribute("aria-hidden")).toBe("true");
  expect(chain?.textContent).toContain("Your agents");
  expect(chain?.textContent).toContain("ticketd command");
  expect(chain?.textContent).toContain("This Workspace");
  const links = Array.from(chain!.querySelectorAll(".map-link")).map((el) =>
    el.getAttribute("data-state"),
  );
  expect(links).toEqual(["off", "off"]);
  expect(
    chain?.querySelector(".chain-tile")?.hasAttribute("data-missing"),
  ).toBe(true);

  const button = within(first).getByRole("button", {
    name: "Install for Claude Code and Codex",
  });
  expect(button.textContent).toBe("Install");
  expect(button.getAttribute("aria-label")).toBe(
    "Install for Claude Code and Codex",
  );

  // While installing, the accessible name becomes "Installing…", not a stale aria-label.
  fireEvent.click(button);
  await settle();
  expect(button.textContent).toBe("Installing…");
  expect(button.getAttribute("aria-label")).toBeNull();

  finishInstall();
  await settle();
});

test("step 1 AgentChain marks the command link connected when only a skill is missing, and names a single agent", async () => {
  vi.mocked(cliClient.check).mockResolvedValue(withCommand);
  vi.mocked(agentSkillsClient.list).mockResolvedValue([
    skill("codex", "Codex", "not_installed"),
  ]);
  render(<Settings />);
  await settle();

  const first = step("Agents can use ticketd");
  const chain = first.querySelector<HTMLElement>('[data-picture="chain"]');
  expect(chain).not.toBeNull();
  expect(chain?.textContent).toContain("Codex");
  expect(chain?.textContent).not.toContain("Your agents");
  const links = Array.from(chain!.querySelectorAll(".map-link")).map((el) =>
    el.getAttribute("data-state"),
  );
  expect(links).toEqual(["off", "on"]);
  expect(
    chain?.querySelector(".chain-tile")?.hasAttribute("data-missing"),
  ).toBe(false);
  const button = within(first).getByRole("button", {
    name: "Install for Codex",
  });
  expect(button.textContent).toBe("Install");
});

test("step 1 omits AgentChain while reading, when unavailable on Linux, or when done", async () => {
  // Reading state (unresolved CLI check).
  let resolveCli!: (status: CliStatus) => void;
  vi.mocked(cliClient.check).mockImplementation(
    () =>
      new Promise((resolve) => {
        resolveCli = resolve;
      }),
  );
  vi.mocked(agentSkillsClient.list).mockResolvedValue(skillsMissing);
  const { unmount } = render(<Settings />);
  await settle();
  expect(
    step("Agents can use ticketd").querySelector('[data-picture="chain"]'),
  ).toBeNull();

  // Unavailable install on Linux: opens Command line instead of drawing AgentChain.
  resolveCli({
    ...noCommand,
    bundled: { platform: "linux", installed: false, in_the_way: null },
  });
  vi.mocked(agentSkillsClient.list).mockResolvedValue(skillsReady);
  await settle();
  unmount();

  vi.mocked(cliClient.check).mockResolvedValue({
    ...noCommand,
    bundled: { platform: "linux", installed: false, in_the_way: null },
  });
  vi.mocked(agentSkillsClient.list).mockResolvedValue(skillsReady);
  const second = render(<Settings />);
  await settle();
  const unavailable = step("Agents can use ticketd");
  expect(unavailable.querySelector('[data-picture="chain"]')).toBeNull();
  fireEvent.click(
    within(unavailable).getByRole("button", { name: "Command line" }),
  );
  expect(
    await screen.findByRole("heading", { level: 1, name: "Command line" }),
  ).toBeTruthy();
  second.unmount();

  // Done state: omits AgentChain.
  vi.mocked(cliClient.check).mockResolvedValue(withCommand);
  vi.mocked(agentSkillsClient.list).mockResolvedValue(skillsReady);
  render(<Settings />);
  await settle();
  expect(
    step("Agents can use ticketd").querySelector('[data-picture="chain"]'),
  ).toBeNull();
});
