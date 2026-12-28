// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { SourcesPage } from "@/features/settings/pages/SourcesPage";
import {
  githubSourceRow,
  sourceSettingsPageId,
} from "@/features/settings/sources/source-rows";
import { SourceActivityContext } from "@/features/tickets/source-activity";
import type { SourceEntry, SourceStatus } from "@/lib/api/sources";
import type { ComponentProps } from "react";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  combineGithubIntegration,
  getGithubReadiness,
  getGithubRepositories,
  type GithubIntegration,
} from "@/lib/api/github";
import { invoke } from "@tauri-apps/api/core";
import { githubSource, githubIntegration } from "@/test/source-fixtures";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(cleanup);

const minutesAgo = (minutes: number) =>
  new Date(Date.now() - minutes * 60_000).toISOString();

const github: SourceEntry = {
  ...githubSource,
  connector: {
    ...githubSource.connector,
    schema: { fields: [] },
    presentation: {
      ...githubSource.connector.presentation!,
      target: {
        field: "repositories",
        label: "Repository",
        example: "owner/name",
        choose: "Choose a repository",
        add: "Add a repository",
      },
    },
  },
  next_id: "github",
};
const linear: SourceEntry = {
  connector: {
    provider: "linear",
    name: "Linear",
    contract_version: 2,
    capabilities: ["discover", "fetch"],
    schema: {
      fields: [
        { key: "api_key", label: "API key", required: true, type: "secret" },
      ],
    },
    presentation: {
      sign_in: {},
      fields: {},
      hosts: [],
      target: {
        field: "team",
        label: "Team",
        example: "Platform",
        choose: "Choose a team",
        add: "Add a team",
      },
    },
  },
  saved: null,
  next_id: "linear",
};
const jira: SourceEntry = {
  connector: {
    provider: "jira",
    name: "Jira",
    contract_version: 2,
    capabilities: ["discover", "fetch"],
    schema: {
      fields: [
        { key: "token", label: "API token", required: true, type: "secret" },
      ],
    },
    presentation: {
      sign_in: {},
      fields: {},
      hosts: [],
      target: {
        field: "projects",
        label: "Project",
        example: "WEB",
        choose: "Choose a project",
        add: "Add a project",
      },
    },
  },
  saved: {
    id: "jira",
    name: "Jira",
    provider: "jira",
    account: "sam",
    config: { projects: ["WEB", "API"] },
    saved_at: "2026-11-01T00:00:00Z",
  },
  development: true,
  next_id: "jira-2",
};
const connectedGithub: SourceEntry = {
  ...github,
  saved: {
    id: "github",
    name: "GitHub",
    provider: "github",
    account: "sam-lee",
    config: {
      repositories: ["northwind/web", "northwind/api", "northwind/ios"],
    },
    saved_at: "2026-11-01T00:00:00Z",
  },
};

function status(
  provider: string,
  connection: string,
  extra: Partial<SourceStatus> = {},
): SourceStatus {
  return {
    provider,
    connection_id: connection,
    health: "synced",
    last_attempt_at: minutesAgo(4),
    last_refreshed_at: minutesAgo(4),
    error: null,
    failing_since: null,
    retry_after: null,
    unavailable_tickets: 0,
    partial_message: null,
    ...extra,
  };
}

function open(
  entries: SourceEntry[],
  sources: SourceStatus[] = [],
  onOpen: (id: string) => void = () => {},
  github: GithubIntegration | null = null,
  extra?: Partial<
    ComponentProps<typeof SourceActivityContext.Provider>["value"]
  >,
) {
  render(
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        sources,
        entries,
        github,
        intervalSecs: null,
        openSettings: () => {},
        refreshAll: async () => {},
        ...extra,
      }}
    >
      <SourcesPage onOpen={onOpen} />
    </SourceActivityContext.Provider>,
  );
}

function row(name: string) {
  const button = screen.getByRole("button", { name: `Open ${name}` });
  return within(button.closest('[role="listitem"]') as HTMLElement);
}

const connected = githubIntegration();
const withRepositories = {
  ...connected,
  repositories: ["web", "api", "ios"].map((name) => ({
    ...connected.repositories[0]!,
    repository: `github.com/northwind/${name}`,
    last_refreshed_at: minutesAgo(4),
  })),
};

test("a list shows each source's logo row, status and what it brings in", () => {
  open(
    [
      connectedGithub,
      {
        ...connectedGithub,
        saved: { ...connectedGithub.saved!, id: "github-2" },
      },
      linear,
      jira,
    ],
    [
      status("github", "github"),
      status("jira", "jira", { last_refreshed_at: minutesAgo(12) }),
    ],
    undefined,
    withRepositories,
  );

  const list = screen.getByRole("list", { name: "Ticket sources" });
  expect(within(list).getAllByRole("listitem")).toHaveLength(3);
  expect(screen.queryByRole("table")).toBeNull();
  expect(screen.getAllByRole("button", { name: "Open GitHub" })).toHaveLength(
    1,
  );

  const gh = row("GitHub");
  expect(gh.getByText("GitHub")).toBeTruthy();
  expect(gh.getByText("Connected")).toBeTruthy();
  expect(
    gh.getByText(
      "Built in · Your gh login · 3 repositories · Refreshed 4 min ago",
    ),
  ).toBeTruthy();

  const lin = row("Linear");
  expect(lin.getByText("Linear")).toBeTruthy();
  expect(lin.getByText("Not connected")).toBeTruthy();
  expect(lin.getByText("Built in · An API key · Nothing yet")).toBeTruthy();

  const custom = row("Jira");
  expect(custom.getByText("Jira")).toBeTruthy();
  expect(custom.getByText("Development")).toBeTruthy();
  expect(custom.getByText("Connected")).toBeTruthy();
  expect(
    custom.getByText(
      "Custom · An API token · 2 projects · Refreshed 12 min ago",
    ),
  ).toBeTruthy();

  for (const item of within(list).getAllByRole("listitem")) {
    expect(item.classList.contains("settings-logo-row")).toBe(true);
    expect(item.querySelector('[data-slot="icon-tile"]')).toBeTruthy();
  }

  expect(
    screen.getByText(
      "Connections stay on this computer. Set them up separately on other devices.",
    ),
  ).toBeTruthy();
});

test("a first visit shows every source Not connected and Nothing yet while keeping the gh login", async () => {
  vi.mocked(invoke)
    .mockResolvedValueOnce({
      id: connected.id,
      repositories: [],
      project_sites_without_rules: connected.project_sites_without_rules,
      has_tracked_tickets: connected.has_tracked_tickets,
    })
    .mockResolvedValueOnce({
      hosts: connected.hosts,
      migration_notices: connected.migration_notices,
    });
  const [saved, readiness] = await Promise.all([
    getGithubRepositories(),
    getGithubReadiness(),
  ]);
  const combined = combineGithubIntegration(saved, readiness);
  expect(githubSourceRow(combined, Date.now()).signsInWith).toBe("octo");
  open([github, linear], [], undefined, combined);
  expect(screen.getAllByText("Not connected")).toHaveLength(2);
  expect(
    row("GitHub").getByText(
      "Built in · octo · Nothing yet · Not refreshed yet",
    ),
  ).toBeTruthy();
  expect(
    row("Linear").getByText("Built in · An API key · Nothing yet"),
  ).toBeTruthy();
  expect(screen.queryByText(/No connections yet/)).toBeNull();
});

test("a rejected sign-in reads Needs sign-in and a missing program reads Unavailable", () => {
  const archived: SourceEntry = {
    ...jira,
    development: false,
    unavailable: true,
    next_id: undefined as unknown as string,
  };
  open(
    [connectedGithub, archived],
    [
      status("github", "github", {
        health: "unavailable",
        error: { code: "unauthenticated", message: "Bad credentials" },
      }),
    ],
    undefined,
    githubIntegration("not_signed_in"),
  );
  expect(row("GitHub").getByText("Needs sign-in")).toBeTruthy();
  expect(row("Jira").getByText("Unavailable")).toBeTruthy();
});

test("a source that is only unreachable stays Connected", () => {
  open(
    [connectedGithub],
    [
      status("github", "github", {
        health: "delayed",
        error: { code: "rate_limited", message: "Try later" },
      }),
    ],
    undefined,
    connected,
  );
  expect(row("GitHub").getByText("Connected")).toBeTruthy();
});

test("selecting a row opens that source's page, saved or not", () => {
  const onOpen = vi.fn();
  open(
    [
      connectedGithub,
      linear,
      { ...jira, saved: { ...jira.saved!, id: "jira-2" } },
    ],
    [],
    onOpen,
  );
  fireEvent.click(screen.getByRole("button", { name: "Open GitHub" }));
  fireEvent.click(screen.getByRole("button", { name: "Open Linear" }));
  fireEvent.click(screen.getByText(/2 projects/));
  expect(onOpen.mock.calls.map(([id]) => id)).toEqual([
    "source-github",
    "source-provider:linear",
    "source-jira-2",
  ]);
});

test("a connection with its own name shows that name", () => {
  open([
    {
      ...linear,
      saved: {
        id: "linear-2",
        name: "Linear · Design",
        provider: "linear",
        account: "sam",
        config: { team: ["design"] },
        saved_at: "2026-11-01T00:00:00Z",
      },
    },
  ]);
  const named = row("Linear · Design");
  expect(named.getByText(/1 team/)).toBeTruthy();
});

test("GitHub readiness failure renders its alert with Retry while the sources list stays visible", () => {
  const checkGithubReadiness = vi.fn();
  open(
    [connectedGithub, linear],
    [],
    undefined,
    { ...withRepositories, hosts: [], migration_notices: [] },
    {
      githubReadinessFailure: describeFailure(
        new Error("gh CLI timed out"),
        "check GitHub sign-in",
      ),
      checkGithubReadiness,
    },
  );
  expect(screen.getByText("Couldn't check GitHub sign-in.")).toBeTruthy();
  expect(row("GitHub").getByText("Connected")).toBeTruthy();
  expect(row("Linear").getByText("Not connected")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(checkGithubReadiness).toHaveBeenCalledOnce();
});

test("Loading sources waits 300 ms before appearing", () => {
  vi.useFakeTimers();
  try {
    open([], [], undefined, null, { catalogLoading: true });
    act(() => void vi.advanceTimersByTime(299));
    expect(screen.queryByText("Loading sources…")).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    expect(screen.getByRole("status").textContent).toBe("Loading sources…");
  } finally {
    vi.useRealTimers();
  }
});

test("sourceSettingsPageId keeps connection ids starting with source- distinct from unsaved provider pages", () => {
  expect(sourceSettingsPageId("github")).toBe("source-github");
  expect(sourceSettingsPageId("source-99")).toBe("source-source-99");
  expect(sourceSettingsPageId("source-github")).toBe("source-source-github");
  expect(sourceSettingsPageId("source-provider:desk-2")).toBe(
    "source-provider:desk-2",
  );
});
