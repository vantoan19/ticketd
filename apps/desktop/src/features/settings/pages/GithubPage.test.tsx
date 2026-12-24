// @vitest-environment jsdom
import {
  act,
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { deferred } from "@/lib/workspace-reads/test-support";
import { SettingsView } from "@/features/settings/SettingsView";
import { SourceActivityContext } from "@/features/tickets/source-activity";
import { invoke } from "@tauri-apps/api/core";
import { sourcesClient } from "@/lib/api/sources";
import {
  getGithubReadiness,
  getGithubRepositories,
  removeGithubRepository,
  signInGithub,
  setGithubProjectLogin,
  type GithubIntegration,
  type GithubReadinessSnapshot,
} from "@/lib/api/github";
import { githubSource } from "@/test/source-fixtures";
import type { SettingsPageId } from "@/features/settings/settings-sections";
import type {
  NavigateSettings,
  SourceControlTarget,
} from "@/lib/settings-navigation";
import { useState } from "react";

vi.mock("@/lib/api/github", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api/github")>()),
  getGithubRepositories: vi.fn(),
  getGithubReadiness: vi.fn(),
  signInGithub: vi.fn(),
  setGithubProjectLogin: vi.fn(),
  removeGithubRepository: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  vi.useRealTimers();
  cleanup();
  vi.resetAllMocks();
  vi.restoreAllMocks();
});

const signedOut: GithubIntegration = {
  id: "github",
  hosts: [
    { host: "github.com", state: "not_signed_in", login: null, message: null },
  ],
  repositories: [],
  migration_notices: [],
};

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

function open(
  integration: GithubIntegration,
  page: SettingsPageId = "source-github",
  sourceControlTarget?: SourceControlTarget,
  prepare?: () => void,
) {
  mockGithub(integration);
  vi.spyOn(sourcesClient, "repositoryRoutes").mockResolvedValue([]);
  prepare?.();
  function Harness({ selected }: { selected: SettingsPageId }) {
    const [opened, setOpened] = useState<{
      page: SettingsPageId;
      target: SourceControlTarget | undefined;
    }>();
    const navigate: NavigateSettings = (page, target) => {
      setOpened({
        page,
        target: target && "githubHost" in target ? target : undefined,
      });
    };
    return (
      <SourceActivityContext
        value={{
          refreshing: false,
          sources: [],
          entries: [githubSource],
          intervalSecs: 300,
          openSettings: () => {},
          refreshAll: async () => {},
        }}
      >
        <SettingsView
          selected={opened?.page ?? selected}
          onRestore={async () => {}}
          onSelect={navigate}
          sourceControlTarget={opened?.target ?? sourceControlTarget}
        />
      </SourceActivityContext>
    );
  }
  const { rerender } = render(<Harness selected={page} />);
  return (selected: SettingsPageId) =>
    rerender(<Harness selected={selected} />);
}

test("Source Control rechecks the targeted host and focuses sign-in after stale readiness", async () => {
  let finishRead: () => void = () => {};
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command !== "get_github_host_readiness") return;
    return new Promise((resolve) => {
      finishRead = () => {
        mockGithub(signedOut);
        resolve(signedOut.hosts[0]);
      };
    });
  });

  open(
    {
      ...signedOut,
      hosts: [
        {
          host: "github.com",
          state: "connected",
          login: "casey",
          message: null,
        },
      ],
    },
    "source-control",
    { githubHost: "github.com" },
  );

  await screen.findByText("Signed in as casey");
  expect(invoke).toHaveBeenCalledWith("get_github_host_readiness", {
    host: "github.com",
  });
  finishRead();
  const signIn = await screen.findByRole("button", { name: "Sign in" });
  await waitFor(() => expect(document.activeElement).toBe(signIn));
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(
        ([command]) => command === "get_github_host_readiness",
      ),
  ).toHaveLength(1);
});

test("Source Control focuses the affected host's sign-in with no issue imports", async () => {
  vi.mocked(signInGithub).mockImplementation(async (_host, onCode) => {
    onCode("ABCD-EFGH");
    return new Promise(() => {});
  });
  open(
    {
      ...signedOut,
      hosts: [
        {
          host: "github.com",
          state: "unavailable",
          login: null,
          message: null,
        },
        {
          host: "github.example.test:8443",
          state: "not_signed_in",
          login: null,
          message: null,
        },
      ],
    },
    "source-control",
    { githubHost: "github.example.test:8443" },
  );

  expect(
    await screen.findByRole("heading", { name: "Source Control", level: 1 }),
  ).toBeTruthy();
  const signIn = await screen.findByRole("button", { name: "Sign in" });
  expect(document.activeElement).toBe(signIn);
  await userEvent.keyboard("{Enter}");

  expect(signInGithub).toHaveBeenCalledWith(
    "github.example.test:8443",
    expect.any(Function),
  );
  expect(screen.getByText("ABCD-EFGH")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Copy code" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Cancel" })).toBeTruthy();
});

test.each([
  {
    state: "unavailable",
    action: "Check again",
    message: "The GitHub CLI request timed out.",
  },
  {
    state: "not_installed",
    action: "Get gh",
    message: "The GitHub CLI executable was not found on PATH.",
  },
  {
    state: "not_signed_in",
    action: "Sign in",
    message: "The GitHub CLI login has expired.",
  },
] as const)(
  "Source Control shows the $state cause and keeps $action available",
  async ({ state, action, message }) => {
    open(
      {
        ...signedOut,
        hosts: [{ host: "github.com", state, login: null, message }],
      },
      "source-control",
    );
    await screen.findByRole("button", { name: action });
    expect(screen.getByText(message)).toBeTruthy();
  },
);

const connected: GithubIntegration = {
  ...signedOut,
  hosts: [
    { host: "github.com", state: "connected", login: "sam-lee", message: null },
  ],
  repositories: [
    {
      repository: "github.com/northwind/payments-api",
      assignee: null,
      labels: [],
      project: { id: "payments", name: "Payments API" },
      project_login: null,
      tracked_tickets: 42,
      last_refreshed_at: null,
      error: null,
    },
    {
      repository: "github.com/northwind/web",
      assignee: null,
      labels: ["bug"],
      project: { id: "website", name: "Website" },
      project_login: "work-account",
      tracked_tickets: 9,
      last_refreshed_at: null,
      error: null,
    },
    {
      repository: "github.com/sam-lee/dotfiles",
      assignee: "sam-lee",
      labels: [],
      project: null,
      project_login: null,
      tracked_tickets: 3,
      last_refreshed_at: null,
      error: null,
    },
  ],
};

test("GitHub issue imports lead to the shared GitHub CLI recovery control", async () => {
  open({ ...connected, hosts: signedOut.hosts });
  const settings = await screen.findByRole(
    "button",
    { name: "Open Source Control" },
    { timeout: 500 },
  );
  expect(screen.getByText("Sign in for github.com.")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Sign in" })).toBeNull();
  expect(screen.getByRole("heading", { name: "Repositories" })).toBeTruthy();
  await userEvent.click(settings);
  expect(
    await screen.findByRole("heading", { name: "Source Control", level: 1 }),
  ).toBeTruthy();
  expect(document.activeElement).toBe(
    await screen.findByRole("button", { name: "Sign in" }),
  );
});

test("GitHub sign-in recovery takes focus while keeping an open Project login draft", async () => {
  const select = open(
    { ...connected, hosts: signedOut.hosts },
    "source-control",
  );
  await userEvent.click(
    await screen.findByRole("button", {
      name: "GitHub login for Payments API",
    }),
  );
  const login = screen.getByRole("textbox", { name: "GitHub CLI login" });
  expect(document.activeElement).toBe(login);
  await userEvent.type(login, "payments-bot");

  select("source-github");
  await userEvent.click(
    await screen.findByRole("button", { name: "Open Source Control" }),
  );
  const signIn = await screen.findByRole("button", { name: "Sign in" });
  expect(document.activeElement).toBe(signIn);
  expect(
    screen.getByRole("textbox", { name: "GitHub CLI login" }),
  ).toHaveProperty("value", "payments-bot");
  await userEvent.click(
    screen.getByRole("button", { name: "GitHub login for Website" }),
  );
  expect(document.activeElement).toBe(screen.getByDisplayValue("work-account"));
});

test("repository rows show matching Project routes and open their filters from the keyboard", async () => {
  open(connected);
  expect(
    await screen.findByText("All open issues → Payments API · 42 tickets"),
  ).toBeTruthy();
  expect(
    screen.getByText("Open issues labeled bug → Website · 9 tickets"),
  ).toBeTruthy();
  expect(
    screen.getByText("Open issues assigned to you → No project · 3 tickets"),
  ).toBeTruthy();

  const row = screen.getByRole("button", { name: "northwind/web" });
  row.focus();
  await userEvent.keyboard("{Enter}");
  expect(row.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByRole("textbox", { name: "Assignee" })).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "GitHub login for Website" }),
  ).toBeNull();
});

test("reviewing an empty filter preview identifies the repository, Project and login without saving", async () => {
  const rule = {
    repository: "github.com/northwind/web",
    assignee: null,
    labels: ["bug"],
  };
  vi.mocked(invoke).mockResolvedValue({
    provider: "github",
    account: "work-account",
    complete: true,
    matched: 0,
    issues: [],
  });
  open(connected);

  const row = await screen.findByRole("button", { name: "northwind/web" });
  row.focus();
  await userEvent.keyboard("{Enter}");
  const scope = screen.getByRole("group", { name: "Repository scope" });
  expect(scope.textContent).toContain("github.com/northwind/web");
  expect(scope.textContent).toContain("Website");
  expect(scope.textContent).toContain("work-account");

  await userEvent.click(
    screen.getByRole("button", { name: "Preview matches" }),
  );
  const review = await screen.findByRole("region", { name: "Preview" });
  expect(review.textContent).toContain("No open issues match these rules");
  expect(review.textContent).toContain("Checked as work-account");
  expect(invoke).toHaveBeenCalledWith("preview_github_repository", { rule });
  expect(invoke).not.toHaveBeenCalledWith(
    "save_github_repository",
    expect.anything(),
  );

  await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(document.activeElement).toBe(row);
  expect(screen.queryByRole("region", { name: "Preview" })).toBeNull();
  expect(invoke).not.toHaveBeenCalledWith(
    "save_github_repository",
    expect.anything(),
  );
});

test("a rate-limited repository preview keeps its draft and exposes details and retry", async () => {
  let attempts = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command !== "preview_github_repository") return;
    if (attempts++ === 0)
      throw { code: "rate_limited", message: "Synthetic GitHub throttle" };
    return {
      provider: "github",
      account: "work-account",
      complete: true,
      matched: 0,
      issues: [],
    };
  });
  open(connected);
  await userEvent.click(
    await screen.findByRole("button", { name: "northwind/web" }),
  );
  await userEvent.type(
    screen.getByRole("textbox", { name: "Assignee" }),
    "octo",
  );
  await userEvent.click(
    screen.getByRole("button", { name: "Preview matches" }),
  );

  const failure = await screen.findByRole("alert");
  expect(failure.textContent).toContain(
    "The service asked ticketd to slow down",
  );
  expect(within(failure).queryByText("Synthetic GitHub throttle")).toBeNull();
  await userEvent.click(
    within(failure).getByRole("button", { name: "Details" }),
  );
  expect(within(failure).getByText("Synthetic GitHub throttle")).toBeTruthy();
  await userEvent.click(within(failure).getByRole("button", { name: "Retry" }));

  await screen.findByRole("region", { name: "Preview" });
  expect(screen.getByRole("textbox", { name: "Assignee" })).toHaveProperty(
    "value",
    "octo",
  );
  expect(invoke).toHaveBeenLastCalledWith("preview_github_repository", {
    rule: {
      repository: "github.com/northwind/web",
      assignee: "octo",
      labels: ["bug"],
    },
  });
  expect(invoke).not.toHaveBeenCalledWith(
    "save_github_repository",
    expect.anything(),
  );
});

test("Refresh now refreshes GitHub and displays the latest successful refresh time", async () => {
  const refresh = vi
    .spyOn(sourcesClient, "refresh")
    .mockImplementation(async () => {
      const timestamp = new Date().toISOString();
      mockGithub({
        ...connected,
        repositories: connected.repositories.map((row) => ({
          ...row,
          last_refreshed_at: timestamp,
        })),
      });
      return {
        imported: [],
        updated: [],
        unchanged: 0,
        failures: [],
        refreshed_at: timestamp,
      };
    });
  open(connected);
  await userEvent.click(
    await screen.findByRole("button", { name: "Refresh now" }),
  );

  expect(refresh).toHaveBeenCalledWith(undefined, "github");
  expect(await screen.findByText(/Refreshed just now/)).toBeTruthy();
});

test("Remove asks before stopping the selected repository and explains what its tickets keep", async () => {
  vi.mocked(removeGithubRepository).mockImplementation(async (repository) => {
    mockGithub({
      ...connected,
      repositories: connected.repositories.filter(
        (entry) => entry.repository !== repository,
      ),
    });
  });
  open(connected);

  const remove = await screen.findByRole(
    "button",
    { name: "Remove northwind/web" },
    { timeout: 500 },
  );
  await userEvent.click(remove);
  const dialog = screen.getByRole("dialog", {
    name: "Stop bringing in northwind/web?",
  });
  expect(
    within(dialog).getByText(
      "Its 9 tickets keep their last synced content and your work.",
    ),
  ).toBeTruthy();
  expect(removeGithubRepository).not.toHaveBeenCalled();
  await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  expect(screen.getByRole("button", { name: "northwind/web" })).toBeTruthy();

  await userEvent.click(remove);
  await userEvent.click(
    within(screen.getByRole("dialog")).getByRole("button", { name: "Remove" }),
  );
  expect(removeGithubRepository).toHaveBeenCalledWith(
    "github.com/northwind/web",
  );
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "northwind/web" })).toBeNull(),
  );
  expect(
    screen.getByRole("button", { name: "northwind/payments-api" }),
  ).toBeTruthy();
});

test("adding the first Enterprise repository checks its full site and offers cancellable sign-in", async () => {
  vi.mocked(invoke).mockResolvedValue({
    host: "github.example.test:8443",
    state: "not_signed_in",
    login: null,
    message: null,
  });
  vi.mocked(signInGithub).mockImplementation(async (_host, onCode) => {
    onCode("ABCD-EFGH");
    return new Promise(() => {});
  });
  open(connected);
  await userEvent.click(
    await screen.findByRole("button", { name: "Add a repository" }),
  );
  const dialog = within(
    screen.getByRole("dialog", { name: "Add a repository" }),
  );
  const host = dialog.getByRole("textbox", { name: "GitHub host" });
  await userEvent.clear(host);
  await userEvent.type(host, "github.example.test:8443");
  await userEvent.click(dialog.getByRole("button", { name: "Check sign-in" }));
  expect(invoke).toHaveBeenCalledWith("get_github_host_readiness", {
    host: "github.example.test:8443",
  });
  await userEvent.click(await dialog.findByRole("button", { name: "Sign in" }));
  expect(signInGithub).toHaveBeenCalledWith(
    "github.example.test:8443",
    expect.any(Function),
  );
  expect(dialog.getByText("ABCD-EFGH")).toBeTruthy();
  await userEvent.click(dialog.getByRole("button", { name: "Cancel sign-in" }));
  expect(invoke).toHaveBeenCalledWith("cancel_github_sign_in", {
    host: "github.example.test:8443",
  });
});

test("a Project can select and clear its GitHub login before adding an import rule", async () => {
  const site = {
    project: { id: "platform", name: "Platform" },
    host: "github.example.test",
    login: null,
  };
  const integration = { ...connected, project_sites_without_rules: [site] };
  vi.mocked(setGithubProjectLogin).mockImplementation(
    async (_project, _host, login) => {
      mockGithub({
        ...integration,
        project_sites_without_rules: [{ ...site, login }],
      });
    },
  );
  open(integration, "source-control");
  await userEvent.click(
    await screen.findByRole("button", { name: "GitHub login for Platform" }),
  );
  const login = screen.getByRole("textbox", { name: "GitHub CLI login" });
  await userEvent.type(login, "platform-bot");
  await userEvent.click(
    screen.getByRole("button", { name: "Save Project login" }),
  );
  expect(setGithubProjectLogin).toHaveBeenCalledWith(
    "platform",
    "github.example.test",
    "platform-bot",
  );
  expect(await screen.findByText("platform-bot")).toBeTruthy();
  await userEvent.click(
    screen.getByRole("button", { name: "GitHub login for Platform" }),
  );
  await userEvent.click(
    screen.getByRole("button", { name: "Use active login" }),
  );
  expect(setGithubProjectLogin).toHaveBeenLastCalledWith(
    "platform",
    "github.example.test",
    null,
  );
  await waitFor(() => expect(screen.queryByText("platform-bot")).toBeNull());
});

test("Project login recovery opens only the editor for the selected Project and full host", async () => {
  const site = {
    project: { id: "website", name: "Website" },
    host: "github.example.test:8443",
    login: "enterprise-user",
  };
  const integration = { ...connected, project_sites_without_rules: [site] };
  vi.mocked(setGithubProjectLogin).mockImplementation(
    async (_project, _host, login) => {
      mockGithub({
        ...integration,
        project_sites_without_rules: [{ ...site, login }],
      });
    },
  );
  open(integration, "source-control", {
    githubHost: "GITHUB.EXAMPLE.TEST:8443",
    projectId: "website",
  });
  const projects = await screen.findByRole(
    "region",
    { name: "Project logins" },
    { timeout: 500 },
  );
  expect(within(projects).getByText("work-account")).toBeTruthy();
  expect(within(projects).getByText("Active GitHub CLI login")).toBeTruthy();
  const login = within(projects).getByRole<HTMLInputElement>("textbox", {
    name: "GitHub CLI login",
  });
  expect(login.value).toBe("enterprise-user");
  await waitFor(() => expect(document.activeElement).toBe(login));
  await userEvent.click(
    within(projects).getByRole("button", { name: "Use active login" }),
  );
  expect(setGithubProjectLogin).toHaveBeenCalledWith(
    "website",
    "github.example.test:8443",
    null,
  );
  await waitFor(() =>
    expect(within(projects).queryByText("enterprise-user")).toBeNull(),
  );
});

test("a Project login draft survives switching Settings pages", async () => {
  const select = open(
    {
      ...connected,
      project_sites_without_rules: [
        {
          project: { id: "platform", name: "Platform" },
          host: "github.example.test",
          login: null,
        },
      ],
    },
    "source-control",
  );
  await userEvent.click(
    await screen.findByRole("button", { name: "GitHub login for Platform" }),
  );
  await userEvent.type(
    screen.getByRole("textbox", { name: "GitHub CLI login" }),
    "platform-bot",
  );
  select("appearance");
  await screen.findByRole("heading", { name: "Appearance", level: 1 });
  expect(
    screen.queryByRole("textbox", { name: "GitHub CLI login" }),
  ).toBeNull();
  select("source-control");
  const input = await screen.findByRole<HTMLInputElement>("textbox", {
    name: "GitHub CLI login",
  });
  expect(input.value).toBe("platform-bot");
});

test("Source control waits 300 ms before announcing Checking GitHub CLI sign-in", async () => {
  vi.useFakeTimers();
  const readiness = deferred<GithubReadinessSnapshot>();
  vi.mocked(getGithubRepositories).mockResolvedValue({
    id: "github",
    repositories: [],
  });
  vi.mocked(getGithubReadiness).mockReturnValue(readiness.promise);
  render(
    <SourceActivityContext
      value={{
        refreshing: false,
        sources: [],
        entries: [githubSource],
        intervalSecs: 300,
        openSettings: () => {},
        refreshAll: async () => {},
      }}
    >
      <SettingsView selected="source-control" onRestore={async () => {}} />
    </SourceActivityContext>,
  );

  await act(async () => {
    vi.advanceTimersByTime(299);
  });
  expect(screen.queryByText("Checking GitHub CLI sign-in…")).toBeNull();

  act(() => vi.advanceTimersByTime(1));
  expect(screen.getByText("Checking GitHub CLI sign-in…")).toBeTruthy();

  await act(async () => {
    readiness.resolve({
      hosts: signedOut.hosts,
      migration_notices: signedOut.migration_notices,
    });
  });
  expect(screen.queryByText("Checking GitHub CLI sign-in…")).toBeNull();
});

test("GitHub and Source Control show saved repositories and Project logins when readiness fails, and Retry rechecks readiness", async () => {
  const select = open(connected, "source-github", undefined, () => {
    vi.mocked(getGithubReadiness).mockRejectedValue(
      new Error("gh CLI timed out"),
    );
  });

  expect(
    await screen.findByRole("button", { name: "northwind/payments-api" }),
  ).toBeTruthy();
  expect(
    await screen.findByText("Couldn't check GitHub sign-in."),
  ).toBeTruthy();

  select("source-control");
  expect(
    await screen.findByRole("button", {
      name: "GitHub login for Payments API",
    }),
  ).toBeTruthy();
  expect(screen.queryByText("Checking GitHub CLI sign-in…")).toBeNull();
  expect(screen.getByText("Couldn't check GitHub sign-in.")).toBeTruthy();

  vi.mocked(getGithubReadiness).mockResolvedValue({
    hosts: connected.hosts,
    migration_notices: [],
  });
  await userEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(await screen.findByText("Signed in as sam-lee")).toBeTruthy();
  expect(getGithubReadiness).toHaveBeenLastCalledWith(true);
});

test("GitHub shows which Project each saved repository's tickets join", async () => {
  open(connected, "source-github", undefined, () => {
    vi.mocked(sourcesClient.repositoryRoutes).mockResolvedValue([
      {
        repository: "github.com/northwind/payments-api",
        project_remote: "github.com/northwind/payments-api",
        project: null,
        archived_project_name: null,
      },
    ]);
  });

  const routes = await screen.findByRole("table", {
    name: "Saved repository routes",
  });
  expect(sourcesClient.repositoryRoutes).toHaveBeenCalledWith("github");
  expect(within(routes).getByText("No project")).toBeTruthy();
  expect(
    within(routes).getByRole("button", {
      name: "Link to project for github.com/northwind/payments-api",
    }),
  ).toBeTruthy();
});
