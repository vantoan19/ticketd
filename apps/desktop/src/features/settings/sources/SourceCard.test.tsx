// @vitest-environment jsdom
import { beaconSource, githubSource } from "@/test/source-fixtures";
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
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { formatTime } from "@/lib/format";
import { ConnectProjectSource } from "@/features/projects/ConnectProjectSource";
import { SourceCard } from "@/features/settings/sources/SourceCard";
import { SettingsNav } from "@/features/settings/SettingsNav";
import { SettingsView } from "@/features/settings/SettingsView";
import { workspaceClient } from "@/lib/api/workspace";
import { SourceActivityContext } from "@/features/tickets/source-activity";
import {
  SourceFailure,
  sourcesClient,
  type DiscoveryPreview,
  type SourceEntry,
  type SourceStatus,
} from "@/lib/api/sources";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

Element.prototype.scrollIntoView ??= () => {};

vi.mock("@/lib/api/sources", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api/sources")>()),
  sourcesClient: {
    list: vi.fn(),
    checkConnection: vi.fn(),
    configurationSummary: vi.fn(),
    repositoryRoutes: vi.fn(),
    projectSourceCandidates: vi.fn(),
    previewConnectSource: vi.fn(),
    connectSource: vi.fn(),
    options: vi.fn(),
    preview: vi.fn(),
    save: vi.fn(),
    add: vi.fn(),
    signIn: vi.fn(),
    rename: vi.fn(),
    remove: vi.fn(),
    refresh: vi.fn(),
    cancelRefresh: vi.fn(),
  },
}));

const entry: SourceEntry = {
  source: {
    ...githubSource.source,
    schema: {
      fields: [
        {
          key: "repositories",
          label: "Repositories",
          help: "Issues from these repositories are discovered. Type owner/name, then press Enter.",
          required: true,
          type: "multi_select",
          options: { source: "dynamic", depends_on: [] },
          allow_custom: true,
          min_items: 1,
          max_items: 2,
          format: "owner_name",
        },
        {
          key: "assignee",
          label: "Assignee",
          required: false,
          type: "text",
          placeholder: "username",
          format: "handle",
        },
      ],
    },
  },
  saved: null,
};

const savedRepositories: SourceEntry = {
  ...entry,
  saved: {
    id: "github-2",
    name: "Backend source",
    provider: "github",
    config: { repositories: ["o/r", "other/repo"] },
    account: "octo",
    saved_at: "2026-01-01T00:00:00Z",
  },
};

const repositoryRoutes = [
  {
    repository: "o/r",
    project_remote: "github.example/o/r",
    project: { id: "p1", name: "Desktop" },
    archived_project_name: null,
  },
  {
    repository: "other/repo",
    project_remote: "github.example/other/repo",
    project: null,
    archived_project_name: null,
  },
];

test("the project column shows saved repository routes while editing discovery", async () => {
  vi.mocked(sourcesClient.repositoryRoutes).mockResolvedValue(repositoryRoutes);
  render(<SourceCard entry={savedRepositories} />);

  const table = await screen.findByRole("table", {
    name: "Saved repository routes",
  });
  expect(sourcesClient.repositoryRoutes).toHaveBeenCalledWith("github-2");
  expect(
    within(table).getByRole("columnheader", { name: "Project" }),
  ).toBeTruthy();
  expect(
    within(table).getByRole("row", { name: /o\/r.*Desktop/ }),
  ).toBeTruthy();
  const unlinked = within(table).getByRole("row", {
    name: /other\/repo.*No project/,
  });
  expect(
    within(unlinked).getByRole("button", { name: /Link to project/ }),
  ).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Remove o/r" }));
  await addRepository("draft/new");
  expect(within(table).getByText("o/r")).toBeTruthy();
  expect(within(table).queryByText("draft/new")).toBeNull();
});

test("an archived repository claim previews No project and cannot be relinked", async () => {
  vi.mocked(sourcesClient.repositoryRoutes).mockResolvedValue([
    {
      ...repositoryRoutes[0]!,
      project: null,
      archived_project_name: "Desktop",
    },
  ]);
  render(<SourceCard entry={savedRepositories} />);

  const table = await screen.findByRole("table", {
    name: "Saved repository routes",
  });
  const row = within(table).getByRole("row", { name: /o\/r/ });
  expect(within(row).getByText("No project")).toBeTruthy();
  expect(within(row).getByText("Desktop is archived")).toBeTruthy();
  expect(
    within(row).queryByRole("button", { name: /Link to project/ }),
  ).toBeNull();
});

function SourceCardWithProjectReview() {
  const [review, setReview] = useState<{
    projectId: string;
    connection: string;
  } | null>(null);
  return (
    <>
      <SourceCard
        entry={savedRepositories}
        onProjectLinked={(projectId, connection) =>
          setReview({ projectId, connection })
        }
      />
      {review && (
        <ConnectProjectSource
          {...review}
          onClose={() => setReview(null)}
          onSetup={() => {}}
          onConnected={() => {}}
        />
      )}
    </>
  );
}

test("linking offers active unclaimed projects and then reviews only backfill", async () => {
  const linked = {
    id: "p2",
    name: "Backend",
    path: "/checkout",
    paths: ["/checkout"],
    remote: "github.example/other/repo",
  };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_projects")
      return [
        { ...linked, remote: null },
        { ...linked, id: "p1", name: "Already claimed" },
        { ...linked, id: "p3", name: "Archived", remote: null, archived: true },
      ];
    if (command === "link_source_repository_project") {
      vi.mocked(sourcesClient.repositoryRoutes).mockResolvedValue([
        repositoryRoutes[0]!,
        {
          ...repositoryRoutes[1]!,
          project: { id: linked.id, name: linked.name },
        },
      ]);
      return linked;
    }
    throw new Error(`Unexpected command ${command}`);
  });
  vi.mocked(sourcesClient.repositoryRoutes).mockResolvedValue(repositoryRoutes);
  vi.mocked(sourcesClient.previewConnectSource).mockResolvedValue({
    provider: "github",
    connection_id: "github-2",
    project_id: linked.id,
    repository: "other/repo",
    project_remote: linked.remote,
    source: "already_listed",
    tickets: ["T-KQ142"],
    fingerprint: "reviewed",
  });
  vi.mocked(sourcesClient.connectSource).mockResolvedValue({
    repository_added: false,
    linked_tickets: ["T-KQ142"],
  });
  render(<SourceCardWithProjectReview />);

  fireEvent.click(
    await screen.findByRole("button", {
      name: "Link to project for other/repo",
    }),
  );
  const picker = await screen.findByRole("combobox", { name: "Project" });
  fireEvent.keyDown(picker, { key: "Enter" });
  const backend = await screen.findByRole("option", { name: "Backend" });
  expect(screen.queryByRole("option", { name: "Already claimed" })).toBeNull();
  expect(screen.queryByRole("option", { name: "Archived" })).toBeNull();
  fireEvent.click(backend);
  fireEvent.click(screen.getByRole("button", { name: "Link project" }));

  const review = await screen.findByRole("dialog", {
    name: "Connect project to Backend source",
  });
  expect(
    await within(review).findByText("Link 1 existing ticket"),
  ).toBeTruthy();
  expect(within(review).queryByText(/Import issues/)).toBeNull();
  fireEvent.click(within(review).getByRole("button", { name: "Confirm" }));
  expect(
    await screen.findByRole("row", { name: /other\/repo.*Backend/ }),
  ).toBeTruthy();
  expect(sourcesClient.connectSource).toHaveBeenCalledWith(
    "github-2",
    "p2",
    "reviewed",
  );
  expect(invoke).toHaveBeenCalledWith("link_source_repository_project", {
    connection: "github-2",
    repository: "other/repo",
    projectId: "p2",
  });
});

test("create project chooses a checkout and uses the saved repository as the Project remote", async () => {
  const created = {
    id: "p3",
    name: "Web Checkout",
    path: "/work/Web checkout",
    paths: ["/work/Web checkout"],
    remote: "github.example/other/repo",
  };
  vi.spyOn(workspaceClient, "chooseFolder").mockResolvedValue(created.path);
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_projects") return [];
    if (command === "create_source_repository_project") return created;
    throw new Error(`Unexpected command ${command}`);
  });
  vi.mocked(sourcesClient.repositoryRoutes).mockResolvedValue(repositoryRoutes);
  vi.mocked(sourcesClient.previewConnectSource).mockResolvedValue({
    provider: "github",
    connection_id: "github-2",
    project_id: created.id,
    repository: "other/repo",
    project_remote: created.remote,
    source: "already_listed",
    tickets: [],
    fingerprint: "reviewed",
  });
  render(<SourceCardWithProjectReview />);

  fireEvent.click(
    await screen.findByRole("button", {
      name: "Link to project for other/repo",
    }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Create project…" }),
  );
  const dialog = await screen.findByRole("dialog", { name: "New project" });
  expect(within(dialog).getByLabelText("Project remote")).toHaveProperty(
    "value",
    created.remote,
  );
  fireEvent.click(within(dialog).getByRole("button", { name: "Choose…" }));
  await within(dialog).findByDisplayValue(created.name);
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Create project" }),
  );

  expect(await screen.findByText("No existing tickets to link.")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("create_source_repository_project", {
    connection: "github-2",
    repository: "other/repo",
    name: created.name,
    path: created.path,
  });
});

test("creating from a stale route asks the person to reload saved repositories", async () => {
  vi.spyOn(workspaceClient, "chooseFolder").mockResolvedValue("/work/checkout");
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_projects") return [];
    if (command === "create_source_repository_project") {
      vi.mocked(sourcesClient.repositoryRoutes).mockResolvedValue(
        repositoryRoutes.slice(0, 1),
      );
      throw {
        code: "source_repository_not_listed",
        message:
          "other/repo is no longer in the saved discovery repositories. Reload the routes and choose a saved repository.",
      };
    }
    throw new Error(`Unexpected command ${command}`);
  });
  vi.mocked(sourcesClient.repositoryRoutes).mockResolvedValue(repositoryRoutes);
  render(<SourceCardWithProjectReview />);

  fireEvent.click(
    await screen.findByRole("button", {
      name: "Link to project for other/repo",
    }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Create project…" }),
  );
  const dialog = await screen.findByRole("dialog", { name: "New project" });
  fireEvent.click(within(dialog).getByRole("button", { name: "Choose…" }));
  await within(dialog).findByDisplayValue("Checkout");
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Create project" }),
  );
  const reload = await within(dialog).findByRole("button", {
    name: "Reload repository routes",
  });
  expect(within(dialog).getByRole("alert").textContent).toContain(
    "Other/repo is no longer in the saved discovery repositories",
  );
  fireEvent.click(reload);

  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Link to project for other/repo" }),
    ).toBeNull(),
  );
  expect(sourcesClient.previewConnectSource).not.toHaveBeenCalled();
});

const preview: DiscoveryPreview = {
  provider: "github",
  account: "octo",
  issues: [
    {
      display: "o/r#1",
      label: "r#1",
      url: "https://github.example/o/r/issues/1",
      title: "First issue",
      assignees: [],
      labels: [],
      updated_at: "",
    },
  ],
  matched: 1,
  complete: true,
};

beforeEach(() => {
  vi.mocked(sourcesClient.options).mockResolvedValue([]);
  vi.mocked(sourcesClient.configurationSummary).mockResolvedValue([]);
  vi.mocked(sourcesClient.repositoryRoutes).mockResolvedValue([]);
  vi.mocked(sourcesClient.projectSourceCandidates).mockResolvedValue([
    {
      source: "github",
      provider: "github",
      connection_id: "github",
      name: "Other source",
    },
    {
      source: "github-2",
      provider: "github",
      connection_id: "github-2",
      name: "Backend source",
    },
  ]);
  vi.mocked(sourcesClient.checkConnection).mockResolvedValue({
    account: "octo",
  });
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  vi.mocked(invoke).mockReset();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

/** The short save state in the panel bar's end slot: the rules' one label. */
function panelStatus() {
  return document.querySelector(".settings-panel-bar-end")?.textContent;
}
function saveBar() {
  return screen.getByRole("region", { name: "Save changes" });
}
const withLabels: SourceEntry = {
  ...entry,
  source: {
    ...entry.source,
    schema: {
      fields: [
        ...entry.source.schema.fields,
        {
          key: "labels",
          label: "Labels",
          required: false,
          type: "multi_select",
          options: { source: "dynamic", depends_on: [] },
          allow_custom: true,
          min_items: 0,
          max_items: 5,
          format: null,
        },
      ],
    },
  },
};
async function addLabel(name: string) {
  const input = screen.getByRole("textbox", { name: /^Labels/ });
  fireEvent.change(input, { target: { value: name } });
  fireEvent.keyDown(input, { key: "Enter" });
  await screen.findByRole("button", { name: `Remove ${name}` });
}

async function addRepository(name: string) {
  const input = screen.getByRole("textbox", { name: /^Repositories/ });
  fireEvent.change(input, { target: { value: name } });
  fireEvent.keyDown(input, { key: "Enter" });
  await screen.findByRole("button", { name: `Remove ${name}` });
}

test("a new source is not configured and cannot be saved before a preview", async () => {
  render(<SourceCard entry={entry} />);
  expect(panelStatus()).toBe("Not configured");
  const save = screen.getByRole("button", { name: "Save" });
  expect((save as HTMLButtonElement).disabled).toBe(true);
  await addRepository("o/r");
  expect(panelStatus()).toBe("Unsaved changes");
  expect((save as HTMLButtonElement).disabled).toBe(true);
  expect(
    screen.queryByText("Preview the matching issues before saving."),
  ).toBeNull();
});

test("Preview matches needs a repository; Sync now needs a saved configuration", async () => {
  render(<SourceCard entry={entry} />);
  const previewButton = () =>
    screen.getByRole("button", {
      name: "Preview matches",
    }) as HTMLButtonElement;
  const refresh = screen.getByRole("button", {
    name: "Sync now",
  }) as HTMLButtonElement;
  expect(previewButton().disabled).toBe(true);
  expect(refresh.disabled).toBe(true);
  await addRepository("o/r");
  expect(previewButton().disabled).toBe(false);
});

test("the repository input invites another repository once one is added", async () => {
  render(<SourceCard entry={entry} />);
  await addRepository("o/r");
  expect(screen.getByPlaceholderText("Add another repository")).toBeTruthy();
  expect(screen.getByText(/Type owner\/name, then press Enter\./)).toBeTruthy();
});

test("preview lists matches, then Save turns discovery on without importing at once", async () => {
  vi.mocked(sourcesClient.preview).mockResolvedValue(preview);
  vi.mocked(sourcesClient.save).mockResolvedValue({
    source: {
      provider: "github",
      config: { repositories: ["o/r"] },
      account: "octo",
      saved_at: "2026-01-01T00:00:00Z",
    },
    preview,
  });
  render(<SourceCard entry={entry} />);
  await addRepository("o/r");
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  const panel = await screen.findByRole("region", { name: "Preview" });
  expect(panel.textContent).toContain("1 issue matches");
  expect(panel.textContent).toContain("First issue");
  expect(panel.textContent).toContain("Nothing imported yet");
  expect(sourcesClient.preview).toHaveBeenCalledWith(
    "github",
    { repositories: ["o/r"] },
    undefined,
    undefined,
    undefined,
  );

  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await screen.findByText(/Matching issues are imported on the next sync/);
  expect(sourcesClient.save).toHaveBeenCalledWith(
    "github",
    { repositories: ["o/r"] },
    undefined,
    undefined,
  );
  expect(panelStatus()).toBe("Saved configuration");
});

test("editing after a preview makes the preview stale and blocks Save", async () => {
  vi.mocked(sourcesClient.preview).mockResolvedValue(preview);
  render(<SourceCard entry={entry} />);
  await addRepository("o/r");
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  await screen.findByRole("region", { name: "Preview" });
  fireEvent.change(screen.getByLabelText(/Assignee/), {
    target: { value: "octo" },
  });
  expect(screen.queryByRole("region", { name: "Preview" })).toBeNull();
  expect(screen.getByText(/rules changed/)).toBeTruthy();
  expect(
    (screen.getByRole("button", { name: "Save" }) as HTMLButtonElement)
      .disabled,
  ).toBe(true);
});

test("an empty preview is allowed and a provider failure keeps the draft", async () => {
  vi.mocked(sourcesClient.preview)
    .mockRejectedValueOnce(
      new SourceFailure("unauthenticated", "GitHub rejected the credential"),
    )
    .mockResolvedValueOnce({ ...preview, issues: [], matched: 0 });
  render(<SourceCard entry={entry} />);
  await addRepository("o/r");
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  expect((await screen.findByRole("alert")).textContent).toContain(
    "The account needs to be connected again.",
  );
  expect(screen.getByRole("button", { name: "Remove o/r" })).toBeTruthy();
  expect(
    (screen.getByRole("button", { name: "Save" }) as HTMLButtonElement)
      .disabled,
  ).toBe(true);

  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  const panel = await screen.findByRole("region", { name: "Preview" });
  expect(panel.textContent).toContain("No open issues match these rules");
  await waitFor(() =>
    expect(
      (screen.getByRole("button", { name: "Save" }) as HTMLButtonElement)
        .disabled,
    ).toBe(false),
  );
});

test("a partial count is labeled as a minimum", async () => {
  vi.mocked(sourcesClient.preview).mockResolvedValue({
    ...preview,
    matched: 200,
    complete: false,
  });
  render(<SourceCard entry={entry} />);
  await addRepository("o/r");
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  const panel = await screen.findByRole("region", { name: "Preview" });
  expect(panel.textContent).toContain("at least 200 issues match");
  expect(panel.textContent).toContain("Showing the first 1");
});

test("field problems from the core appear beside their fields", async () => {
  vi.mocked(sourcesClient.preview).mockRejectedValue(
    new SourceFailure("invalid_configuration", "invalid", null, [
      { field: "assignee", message: "must be a username" },
    ]),
  );
  render(<SourceCard entry={entry} />);
  await addRepository("o/r");
  fireEvent.change(screen.getByLabelText(/Assignee/), {
    target: { value: "-x-" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  await screen.findByText("Assignee must be a username");
  expect(screen.getByLabelText(/Assignee/).getAttribute("aria-invalid")).toBe(
    "true",
  );
});

test("conditional settings, advanced fields and setup links use the source schema", async () => {
  const richer: SourceEntry = {
    ...entry,
    source: {
      ...entry.source,
      schema: {
        fields: [
          ...entry.source.schema.fields,
          { key: "site", label: "Site", type: "text", required: false },
          {
            key: "project",
            label: "Project key",
            type: "text",
            show_if: "site",
            advanced: true,
            required: true,
            placeholder: "ENG-1",
            help: "Use the key from the project settings.",
            pattern: {
              regex: "^ENG-[0-9]+$",
              message: "must use an engineering key",
            },
          },
          {
            key: "setup",
            label: "Set up the connection",
            required: false,
            type: "link",
            url: "https://example.com/setup",
          },
          {
            key: "unsafe",
            label: "Unsafe link",
            required: false,
            type: "link",
            url: "http://example.com/setup",
          },
          {
            key: "unbound",
            label: "Unbound link",
            required: false,
            type: "link",
            url: "https:example.com/setup",
          },
        ],
      },
    },
  };
  vi.mocked(sourcesClient.preview).mockRejectedValue({
    code: "invalid_configuration",
    message: "configuration invalid",
    fields: [
      { message: "This account and site cannot be used together." },
      { field: "project", message: "must use an engineering key" },
    ],
  });
  render(<SourceCard entry={richer} />);
  expect(
    screen
      .getByRole("link", { name: "Set up the connection" })
      .getAttribute("href"),
  ).toBe("https://example.com/setup");
  expect(screen.queryByRole("link", { name: "Unsafe link" })).toBeNull();
  expect(screen.queryByRole("link", { name: "Unbound link" })).toBeNull();
  expect(screen.queryByRole("textbox", { name: "Project key" })).toBeNull();

  await addRepository("o/r");
  fireEvent.change(screen.getByLabelText(/Site/), {
    target: { value: "example" },
  });
  expect(screen.queryByRole("textbox", { name: "Project key" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Advanced settings" }));
  const project = screen.getByLabelText(/Project key/);
  expect(project.getAttribute("placeholder")).toBe("ENG-1");
  expect(project.getAttribute("aria-required")).toBe("true");
  expect(
    screen.getByText("Use the key from the project settings."),
  ).toBeTruthy();
  fireEvent.change(project, { target: { value: "bad" } });
  fireEvent.click(screen.getByRole("button", { name: "Advanced settings" }));
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  await screen.findByText("This account and site cannot be used together.");
  expect(
    screen.getByText("Project key must use an engineering key"),
  ).toBeTruthy();
  expect(
    screen.getByLabelText(/Project key/).getAttribute("aria-invalid"),
  ).toBe("true");

  fireEvent.change(screen.getByLabelText(/Site/), { target: { value: "" } });
  expect(screen.queryByRole("textbox", { name: "Project key" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  expect(sourcesClient.preview).toHaveBeenLastCalledWith(
    "github",
    { repositories: ["o/r"] },
    undefined,
    undefined,
    undefined,
  );
});

test("a saved configuration is shown as saved until edited", () => {
  render(
    <SourceCard
      entry={{
        ...entry,
        saved: {
          provider: "github",
          config: { repositories: ["o/r"], assignee: "octo" },
          account: "octo",
          saved_at: "2026-01-01T00:00:00Z",
        },
      }}
    />,
  );
  expect(panelStatus()).toBe("Saved configuration");
  expect((screen.getByLabelText(/Assignee/) as HTMLInputElement).value).toBe(
    "octo",
  );
  fireEvent.change(screen.getByLabelText(/Assignee/), {
    target: { value: "someone" },
  });
  expect(panelStatus()).toBe("Unsaved changes");
  expect(screen.getByText(/still applies until you save/)).toBeTruthy();
});

test("dynamic suggestions come from the source and can be picked", async () => {
  vi.useFakeTimers();
  vi.mocked(sourcesClient.options).mockResolvedValue([
    { value: "o/alpha", label: "o/alpha", description: "Private" },
  ]);
  render(<SourceCard entry={entry} />);
  fireEvent.focus(screen.getByLabelText(/Repositories/));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(300);
  });
  expect(sourcesClient.options).toHaveBeenCalledWith(
    "github",
    "repositories",
    "",
    {},
    undefined,
    undefined,
    undefined,
  );
  fireEvent.click(screen.getByRole("button", { name: "Add o/alpha" }));
  expect(screen.getByRole("button", { name: "Remove o/alpha" })).toBeTruthy();
});

test("the account is checked once on opening, apart from the saved rules", async () => {
  render(<SourceCard entry={entry} />);
  // Signed in, but no rules are saved: the workspace is not connected yet.
  await screen.findByText("Signed in as octo");
  expect(screen.getByText("Not connected")).toBeTruthy();
  expect(sourcesClient.checkConnection).toHaveBeenCalledTimes(1);
  vi.mocked(sourcesClient.checkConnection).mockRejectedValue(
    new SourceFailure("unauthenticated", "GitHub rejected the credential"),
  );
  fireEvent.click(screen.getByRole("button", { name: "Check connection" }));
  await screen.findByText("Not signed in to GitHub");
  expect(screen.queryByText(/rejected the credential/)).toBeNull();
});

test("a connection check that needs required settings shows the field to complete", async () => {
  vi.mocked(sourcesClient.checkConnection).mockRejectedValueOnce(
    new SourceFailure(
      "invalid_configuration",
      "settings are incomplete",
      null,
      [{ field: "repositories", message: "are required for this check" }],
    ),
  );
  render(<SourceCard entry={entry} />);
  await screen.findByText("Connection settings need attention");
  expect(
    screen.getByText("Repositories are required for this check"),
  ).toBeTruthy();

  await addRepository("o/r");
  expect(
    screen.queryByText("Repositories are required for this check"),
  ).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Check connection" }));
  await screen.findByText("Signed in as octo");
});

test("a hidden source page does not check the account until it is shown", async () => {
  const { rerender } = render(<SourceCard entry={entry} hidden />);
  await act(async () => {});
  expect(sourcesClient.checkConnection).not.toHaveBeenCalled();
  rerender(<SourceCard entry={entry} />);
  await screen.findByText("Signed in as octo");
});

test("the section list has no entry for a connection, available or saved", async () => {
  vi.mocked(sourcesClient.list).mockResolvedValue([entry]);
  render(<SettingsNav onBack={() => {}} />);
  const group = await screen.findByRole("group", { name: "Connections" });
  expect(
    within(group)
      .getAllByRole("button")
      .map((button) => button.textContent),
  ).toEqual(["Ticket sources", "Plugins", "Source Control"]);
  expect(screen.queryByRole("button", { name: "GitHub" })).toBeNull();
});

test("opening a source focuses its page title, named for the source", async () => {
  vi.mocked(sourcesClient.list).mockResolvedValue([entry]);
  const props = { onRestore: async () => {} };
  const { rerender } = render(
    <SettingsView {...props} selected="appearance" />,
  );
  await screen.findByRole("heading", { level: 1, name: "Appearance" });
  rerender(<SettingsView {...props} selected="source-github" />);
  expect(document.activeElement).toBe(
    screen.getByRole("heading", { level: 1, name: "GitHub" }),
  );
});

test("switching settings sections retains the source draft and its preview", async () => {
  vi.mocked(sourcesClient.list).mockResolvedValue([
    { ...entry, source: { ...entry.source, provider: "example" } },
  ]);
  vi.mocked(sourcesClient.preview).mockResolvedValue(preview);
  const props = { onRestore: async () => {} };
  const { rerender, unmount } = render(
    <SettingsView {...props} selected="source-provider:example" />,
  );
  await screen.findByRole("heading", { name: "Discovery" });
  await addRepository("o/r");
  fireEvent.change(screen.getByLabelText(/Assignee/), {
    target: { value: "octo" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  await screen.findByRole("region", { name: "Preview" });
  expect(screen.getByRole("button", { name: "Save" })).toHaveProperty(
    "disabled",
    false,
  );

  rerender(<SettingsView {...props} selected="appearance" />);
  expect(screen.queryByRole("heading", { name: "Discovery" })).toBeNull();
  expect(screen.queryByRole("textbox", { name: /Assignee/ })).toBeNull();
  rerender(<SettingsView {...props} selected="source-provider:example" />);
  expect(screen.getByLabelText(/Assignee/)).toHaveProperty("value", "octo");
  expect(screen.getByRole("region", { name: "Preview" }).textContent).toContain(
    "First issue",
  );
  expect(screen.getByRole("button", { name: "Save" })).toHaveProperty(
    "disabled",
    false,
  );
  fireEvent.click(screen.getByRole("button", { name: "Discard changes" }));
  expect(screen.getByLabelText(/Assignee/)).toHaveProperty("value", "");
  expect(screen.queryByRole("region", { name: "Preview" })).toBeNull();

  // Drafts belong to this Settings visit, not a later workspace or visit.
  unmount();
  render(<SettingsView {...props} selected="source-provider:example" />);
  expect(await screen.findByLabelText(/Assignee/)).toHaveProperty("value", "");
});

test("opening a source for the first time uses its latest saved configuration", () => {
  const saved = (assignee: string): SourceEntry => ({
    ...entry,
    source: { ...entry.source, provider: "example" },
    saved: {
      provider: "example",
      config: { repositories: ["o/r"], assignee },
      account: "octo",
      saved_at: "2026-02-01T00:00:00Z",
    },
  });
  const view = (
    assignee: string,
    selected: "appearance" | "source-example",
  ) => (
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        sources: [],
        entries: [saved(assignee)],
        intervalSecs: 300,
        openSettings: () => {},
        refreshAll: async () => {},
      }}
    >
      <SettingsView selected={selected} onRestore={async () => {}} />
    </SourceActivityContext.Provider>
  );
  const { rerender } = render(view("before", "appearance"));
  rerender(view("after", "appearance"));
  rerender(view("after", "source-example"));
  expect(screen.getByLabelText(/Assignee/)).toHaveProperty("value", "after");
});

test("a saved source says how often it refreshes, when it last did, and the core's checked-ticket total", () => {
  render(
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        sources: [
          {
            provider: "github",
            health: "synced",
            last_attempt_at: "2026-02-01T00:00:00Z",
            last_refreshed_at: new Date(Date.now() - 4 * 60_000).toISOString(),
            last_checked_tickets: 18,
            error: null,
            failing_since: null,
            retry_after: null,
            unavailable_tickets: 0,
            partial_message: null,
          },
        ],
        entries: null,
        intervalSecs: 300,
        openSettings: () => {},
        refreshAll: async () => {},
      }}
    >
      <SourceCard
        entry={{
          ...entry,
          saved: {
            provider: "github",
            config: { repositories: ["o/r"] },
            account: "octo",
            saved_at: "2026-02-01T00:00:00Z",
          },
        }}
      />
    </SourceActivityContext.Provider>,
  );
  expect(screen.getByText(/every 5 minutes while it is open/)).toBeTruthy();
  expect(screen.getByText(/Synced 4 min ago/)).toBeTruthy();
  expect(screen.getByText(/18 GitHub tickets checked/)).toBeTruthy();
});

test("rules equal to the saved configuration are not described as changed", async () => {
  vi.mocked(sourcesClient.preview).mockResolvedValue(preview);
  render(
    <SourceCard
      entry={{
        ...entry,
        saved: {
          provider: "github",
          config: { repositories: ["o/r"] },
          account: "octo",
          saved_at: "2026-02-01T00:00:00Z",
        },
      }}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Remove o/r" }));
  await addRepository("o/r");
  expect(panelStatus()).toBe("Saved configuration");
  expect(screen.queryByText(/The rules changed/)).toBeNull();
  expect(
    screen.getByText(/These rules are the saved configuration/),
  ).toBeTruthy();
});

test("an unavailable source never claims a fresh sync or a green configuration", () => {
  const { container } = render(
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        sources: [
          {
            provider: "github",
            health: "unavailable",
            last_attempt_at: new Date().toISOString(),
            last_refreshed_at: new Date(Date.now() - 4 * 60_000).toISOString(),
            error: {
              code: "unauthenticated",
              message: "GitHub rejected the sign-in.",
            },
            failing_since: new Date().toISOString(),
            retry_after: null,
            unavailable_tickets: 2,
            partial_message: null,
          },
        ],
        entries: null,
        intervalSecs: 300,
        openSettings: () => {},
        refreshAll: async () => {},
      }}
    >
      <SourceCard
        entry={{
          ...entry,
          saved: {
            provider: "github",
            config: { repositories: ["o/r"] },
            account: "octo",
            saved_at: "2026-02-01T00:00:00Z",
          },
        }}
      />
    </SourceActivityContext.Provider>,
  );
  expect(screen.getByText(/Last synced 4 min ago/)).toBeTruthy();
  expect(screen.queryByText(/^Synced/)).toBeNull();
  expect(screen.getByText(/GitHub is unavailable/)).toBeTruthy();
  expect(screen.getByText("Connected as octo")).toBeTruthy();
  // The saved configuration is a separate fact and is not shown as healthy.
  expect(panelStatus()).toBe("Saved configuration");
  expect(
    container.querySelector('[data-slot="status-dot"][data-tone="positive"]'),
  ).toBeNull();
});

test("a saved source without a credential shows one row that says how to sign in", async () => {
  vi.mocked(sourcesClient.checkConnection).mockRejectedValue(
    new SourceFailure("unauthenticated", "no GitHub credential found"),
  );
  render(
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        sources: [
          {
            provider: "github",
            health: "unavailable",
            last_attempt_at: new Date().toISOString(),
            last_refreshed_at: null,
            error: {
              code: "unauthenticated",
              message: "no GitHub credential found",
            },
            failing_since: new Date().toISOString(),
            retry_after: null,
            unavailable_tickets: 0,
            partial_message: null,
          },
        ],
        entries: null,
        intervalSecs: 300,
        openSettings: () => {},
        refreshAll: async () => {},
      }}
    >
      <SourceCard
        entry={{
          ...entry,
          saved: {
            provider: "github",
            config: { repositories: ["o/r"] },
            account: "octo",
            saved_at: "2026-02-01T00:00:00Z",
          },
        }}
      />
    </SourceActivityContext.Provider>,
  );
  await screen.findByText("Not signed in to GitHub");
  expect(
    screen.getByText(
      "Run “gh auth login” in a terminal, then choose Check connection.",
    ),
  ).toBeTruthy();
  expect(screen.queryByText(/needs to be connected again/)).toBeNull();
  // The same cause is not told a second time, nor does the first row claim a connection.
  expect(screen.queryByText(/GitHub is unavailable/)).toBeNull();
  expect(screen.queryByText("Connected as octo")).toBeNull();
  expect(screen.getByText("Saved for octo")).toBeTruthy();
});

test("a replacement cannot turn a draft key into public configuration", () => {
  function source(type: "text" | "secret", revision: string): SourceEntry {
    return {
      ...entry,
      source: {
        ...entry.source,
        schema: {
          fields: [
            ...entry.source.schema.fields,
            { key: "token", label: "Token", required: false, type },
          ],
        },
      },
      extension: {
        id: "github",
        version: "1",
        path: "/fixture",
        approval_revision: revision,
        development: false,
        hosts: [],
        command: "example",
        stopped: false,
        bundled: false,
      },
    };
  }
  const { rerender } = render(<SourceCard entry={source("secret", "a")} />);
  fireEvent.change(screen.getByLabelText(/Token/), {
    target: { value: "synthetic-only" },
  });
  fireEvent.change(screen.getByLabelText(/Assignee/), {
    target: { value: "octo" },
  });
  rerender(<SourceCard entry={source("text", "b")} />);
  expect(screen.getByLabelText(/Token/)).toHaveProperty("value", "");
  expect(screen.getByLabelText(/Assignee/)).toHaveProperty("value", "octo");
  expect(sourcesClient.configurationSummary).toHaveBeenLastCalledWith(
    "github",
    { assignee: "octo" },
    "b",
  );
});

const credentialSource = {
  source: {
    ...beaconSource.source,
    schema: {
      fields: [
        ...beaconSource.source.schema.fields,
        {
          key: "api_key",
          label: "API key",
          required: true,
          type: "secret" as const,
        },
      ],
    },
  },
  saved: { ...beaconSource.saved!, id: "beacon", secret_fields: ["api_key"] },
  connection_revision: "original",
};

async function openRecovery() {
  vi.mocked(sourcesClient.checkConnection).mockRejectedValueOnce(
    new SourceFailure("unauthenticated", "The key expired"),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Check connection" }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Re-enter credentials" }),
  );
}

async function recoverCredentials() {
  await openRecovery();
  const dialog = within(
    await screen.findByRole("dialog", { name: "Re-enter credentials" }),
  );
  fireEvent.change(dialog.getByLabelText(/API key/), {
    target: { value: "replacement" },
  });
  fireEvent.click(dialog.getByRole("button", { name: "Save credentials" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
}

test("a catalog refresh before credential recovery supplies the revision for the same saved connection", async () => {
  const { rerender } = render(<SourceCard entry={credentialSource} />);
  rerender(
    <SourceCard
      entry={{ ...credentialSource, connection_revision: "refreshed" }}
    />,
  );
  vi.mocked(sourcesClient.signIn).mockResolvedValue(credentialSource.saved);
  await recoverCredentials();
  expect(sourcesClient.signIn).toHaveBeenCalledWith(
    "beacon",
    { api_key: "replacement" },
    "beacon",
    "refreshed",
    undefined,
  );
});

test("credential recovery uses each new revision after saving rules and replacing a key before the shared catalog refreshes", async () => {
  const saved = { ...credentialSource.saved, config: { team: "OPS" } };
  const matches = {
    ...preview,
    provider: saved.provider,
    account: saved.account,
  };
  vi.mocked(sourcesClient.preview).mockResolvedValue(matches);
  vi.mocked(sourcesClient.save).mockResolvedValue({
    source: saved,
    preview: matches,
  });
  vi.mocked(sourcesClient.signIn).mockResolvedValue(saved);
  vi.mocked(sourcesClient.list).mockResolvedValue([
    { ...credentialSource, saved, connection_revision: "after-save" },
  ]);
  const { rerender } = render(<SourceCard entry={credentialSource} />);
  fireEvent.change(screen.getByPlaceholderText("e.g. PLATFORM"), {
    target: { value: "OPS" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  await screen.findByRole("region", { name: "Preview" });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await screen.findByText(/Matching issues are imported on the next sync/);
  await recoverCredentials();
  expect(sourcesClient.signIn).toHaveBeenLastCalledWith(
    saved.id,
    { api_key: "replacement" },
    saved.provider,
    "after-save",
    undefined,
  );
  rerender(
    <SourceCard
      entry={{ ...credentialSource, saved, connection_revision: "after-save" }}
    />,
  );
  vi.mocked(sourcesClient.list).mockResolvedValue([
    { ...credentialSource, saved, connection_revision: "after-credential" },
  ]);
  await recoverCredentials();
  expect(sourcesClient.signIn).toHaveBeenLastCalledWith(
    saved.id,
    { api_key: "replacement" },
    saved.provider,
    "after-credential",
    undefined,
  );
});

test("a second connection never reuses the first connection's revision or follows a changed account with identical rules", async () => {
  const source = {
    ...credentialSource.saved,
    id: "beacon-2",
    name: "Second",
    account: "user2",
  };
  const matches = {
    ...preview,
    provider: source.provider,
    account: source.account,
  };
  vi.mocked(sourcesClient.preview).mockResolvedValue(matches);
  vi.mocked(sourcesClient.add).mockResolvedValue({ source, preview: matches });
  vi.mocked(sourcesClient.list).mockResolvedValue([
    credentialSource,
    {
      ...credentialSource,
      saved: { ...source, account: "another" },
      connection_revision: "different-account",
    },
  ]);
  render(
    <CollidingSettingsHarness
      initialEntries={[{ ...credentialSource, next_id: source.id }]}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Open Beacon Tracker" }));
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Add another Beacon Tracker connection",
    }),
  );
  fireEvent.change(screen.getByLabelText("Connection name"), {
    target: { value: source.name },
  });
  fireEvent.change(screen.getByPlaceholderText("e.g. PLATFORM"), {
    target: { value: "PLATFORM" },
  });
  fireEvent.change(screen.getByLabelText(/API key/), {
    target: { value: "new key" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  await screen.findByRole("region", { name: "Preview" });
  fireEvent.click(screen.getByRole("button", { name: "Add connection" }));
  await screen.findByRole("button", { name: "Rename Second" });
  await openRecovery();
  await screen.findByText(/changed elsewhere since it was loaded/);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(sourcesClient.signIn).not.toHaveBeenCalled();
});

test("credential replacement stays signed in through an unavailable health read", async () => {
  const saved = {
    id: "credential-example",
    provider: "github",
    config: { repositories: ["o/r"] },
    account: "octo",
    saved_at: "2026-02-01T00:00:00Z",
    secret_fields: ["api_key"],
  };
  let rejectCheck: (error: SourceFailure) => void = () => {};
  vi.mocked(sourcesClient.checkConnection).mockImplementationOnce(
    () =>
      new Promise((_resolve, reject) => {
        rejectCheck = reject;
      }),
  );
  vi.mocked(sourcesClient.signIn).mockResolvedValue({
    ...saved,
    session_secret_fields: ["api_key"],
  });
  const failedHealth: SourceStatus = {
    provider: saved.provider,
    connection_id: saved.id,
    health: "unavailable",
    last_attempt_at: null,
    last_refreshed_at: null,
    error: {
      code: "unauthenticated",
      message: "The tracker rejected the key",
    },
    failing_since: null,
    retry_after: null,
    unavailable_tickets: 0,
    partial_message: null,
  };
  const readHealth = vi
    .fn(async () => {})
    .mockRejectedValueOnce(new Error("Health read failed"));
  function Fixture({ revision }: { revision: string }) {
    const [shown, setShown] = useState(true);
    const [verifiedCredentials, setVerifiedCredentials] = useState(
      new Map<string, { account: string; read: number }>(),
    );
    const [failure, setFailure] = useState(0);
    return (
      <SourceActivityContext.Provider
        value={{
          refreshing: false,
          sources: [failedHealth],
          entries: null,
          intervalSecs: 300,
          openSettings: () => {},
          refreshAll: async () => {},
          verifiedCredentials,
          healthReadFailure: failure,
          readHealth: (verified) => {
            const generation = readHealth.mock.calls.length + 2;
            if (verified)
              setVerifiedCredentials(
                new Map([
                  [
                    verified.connection,
                    { account: verified.account, read: generation },
                  ],
                ]),
              );
            void readHealth().then(
              () => setVerifiedCredentials(new Map()),
              () => setFailure(generation),
            );
          },
        }}
      >
        <button type="button" onClick={() => setShown(!shown)}>
          Toggle source page
        </button>
        {shown && (
          <SourceCard
            entry={{
              ...entry,
              source: {
                ...entry.source,
                schema: {
                  fields: [
                    ...entry.source.schema.fields,
                    {
                      key: "api_key",
                      label: "API key",
                      required: true,
                      type: "secret",
                    },
                    {
                      key: "conditional_key",
                      label: "Conditional credential",
                      required: false,
                      type: "secret",
                      show_if: "assignee",
                    },
                  ],
                },
              },
              saved:
                revision === "displayed"
                  ? saved
                  : {
                      ...saved,
                      config: { ...saved.config, address: "changed.example" },
                    },
              connection_revision: revision,
              extension: {
                id: "github",
                version: "1",
                path: "/fixture",
                approval_revision: revision + "-approval",
                development: false,
                hosts: [],
                command: "example",
                stopped: false,
                bundled: false,
              },
            }}
          />
        )}
      </SourceActivityContext.Provider>
    );
  }
  const { rerender } = render(<Fixture revision="displayed" />);
  await screen.findByText("Needs sign-in");
  rerender(<Fixture revision="refreshed" />);
  fireEvent.click(screen.getByRole("button", { name: "Re-enter credentials" }));
  const dialog = within(
    screen.getByRole("dialog", { name: "Re-enter credentials" }),
  );
  const input = dialog.getByLabelText(/API key/);
  expect(input.getAttribute("type")).toBe("password");
  expect(input.getAttribute("value")).toBe("");
  expect(
    dialog.queryByLabelText(/Repositories|Conditional credential/),
  ).toBeNull();
  fireEvent.change(input, {
    target: { value: "synthetic replacing credential" },
  });
  rerender(<Fixture revision="changed" />);
  fireEvent.click(dialog.getByRole("button", { name: "Save credentials" }));
  await screen.findByText(/credentials last until ticketd closes/);
  expect(readHealth).toHaveBeenCalledOnce();
  await screen.findByText("Signed in as octo");
  await act(async () => {
    rejectCheck(
      new SourceFailure("unauthenticated", "The prior token expired"),
    );
  });
  expect(sourcesClient.signIn).toHaveBeenCalledWith(
    "credential-example",
    {
      api_key: "synthetic replacing credential",
    },
    "github",
    "displayed",
    "displayed-approval",
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByText("Needs sign-in")).toBeNull();
  expect(
    screen.queryByRole("button", { name: "Re-enter credentials" }),
  ).toBeNull();
  expect(screen.getByText("Signed in as octo")).toBeTruthy();
  const toggle = screen.getByRole("button", { name: "Toggle source page" });
  fireEvent.click(toggle);
  fireEvent.click(toggle);
  expect(screen.getByText("Signed in as octo")).toBeTruthy();
  expect(screen.queryByText("Needs sign-in")).toBeNull();
  fireEvent.click(
    await screen.findByRole("button", { name: "Retry health check" }),
  );
  await screen.findByText("Needs sign-in");
  expect(readHealth).toHaveBeenCalledTimes(2);
  expect(
    screen.queryByRole("button", { name: "Retry health check" }),
  ).toBeNull();
});

test("discovery uses the core's imported references and Discard restores saved rules", async () => {
  vi.mocked(sourcesClient.preview).mockResolvedValue({
    ...preview,
    new: 0,
    already_here: 1,
    issues: [{ ...preview.issues[0]!, ticket: "T-KQ142" }],
  });
  render(
    <SourceCard
      entry={{
        ...entry,
        saved: {
          provider: "github",
          config: { repositories: ["o/r"] },
          account: "octo",
          saved_at: "2026-01-01T00:00:00Z",
        },
      }}
    />,
  );
  for (const name of ["Connection", "Discovery", "Sync"])
    expect(screen.getByRole("heading", { name })).toBeTruthy();
  fireEvent.change(screen.getByLabelText(/Assignee/), {
    target: { value: "someone" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  const table = await screen.findByRole("table");
  expect(
    within(table)
      .getAllByRole("columnheader")
      .map((cell) => cell.textContent),
  ).toEqual(["Issue", "Title", "In ticketd"]);
  expect(screen.getByText("0 new · 1 already here")).toBeTruthy();
  expect(table.textContent).toContain("Already T-KQ142");
  fireEvent.click(screen.getByRole("button", { name: "Discard changes" }));
  expect(screen.getByLabelText(/Assignee/)).toHaveProperty("value", "");
  expect(panelStatus()).toBe("Saved configuration");
  expect(screen.getByRole("button", { name: "Save" })).toHaveProperty(
    "disabled",
    true,
  );
});

test("optional fields show grey examples and an Optional marker, not saved-looking values", () => {
  render(<SourceCard entry={entry} />);
  expect(screen.getByPlaceholderText("e.g. acme/billing-api")).toBeTruthy();
  expect(screen.getByPlaceholderText("e.g. octocat")).toBeTruthy();
  expect(screen.queryByPlaceholderText("Anyone")).toBeNull();
  expect(screen.getAllByText("Optional").length).toBeGreaterThan(0);
});

test("the section list puts Connections after AI and before Help", async () => {
  vi.mocked(sourcesClient.list).mockResolvedValue([entry]);
  render(<SettingsNav onBack={() => {}} />);
  await screen.findByRole("group", { name: "Connections" });
  const groups = screen
    .getAllByRole("group")
    .map((group) => group.getAttribute("aria-label"));
  expect(groups).toEqual([
    "Preferences",
    "Workspace",
    "AI",
    "Connections",
    "Help",
  ]);
});

test("the panel bar and the save bar follow the draft: not configured, unsaved, ready to save, saved", async () => {
  vi.mocked(sourcesClient.preview).mockResolvedValue(preview);
  vi.mocked(sourcesClient.save).mockResolvedValue({
    source: {
      provider: "github",
      config: { repositories: ["o/r"] },
      account: "octo",
      saved_at: "2026-01-01T00:00:00Z",
    },
    preview,
  });
  render(<SourceCard entry={entry} />);
  expect(panelStatus()).toBe("Not configured");
  expect(saveBar().textContent).toContain("Not configured. Add a repository");

  await addRepository("o/r");
  expect(panelStatus()).toBe("Unsaved changes");
  expect(saveBar().textContent).toContain(
    "Unsaved changes. Preview the matching issues before saving.",
  );

  fireEvent.click(
    within(saveBar()).getByRole("button", { name: "Preview matches" }),
  );
  await screen.findByRole("region", { name: "Preview" });
  expect(panelStatus()).toBe("Ready to save");
  expect(saveBar().textContent).toContain("Preview is current.");
  // The preview is current, so the button that makes one goes away.
  expect(
    within(saveBar()).queryByRole("button", { name: "Preview matches" }),
  ).toBeNull();

  fireEvent.click(within(saveBar()).getByRole("button", { name: "Save" }));
  await screen.findByText(/Matching issues are imported on the next sync/);
  expect(panelStatus()).toBe("Saved configuration");
  expect(saveBar().textContent).toMatch(/saved/i);
  expect(
    within(saveBar())
      .getByRole("button", { name: "Discard changes" })
      .hasAttribute("disabled"),
  ).toBe(true);
});

test("the save actions live in the save bar, not in the Discovery section", () => {
  render(<SourceCard entry={entry} />);
  const discovery = screen.getByRole("region", { name: "Discovery" });
  for (const name of ["Save", "Discard changes", "Preview matches"]) {
    expect(within(saveBar()).getByRole("button", { name })).toBeTruthy();
    expect(within(discovery).queryByRole("button", { name })).toBeNull();
  }
});

test("the source's readback follows draft changes and preserves emphasis", async () => {
  vi.mocked(sourcesClient.configurationSummary)
    .mockResolvedValueOnce([{ text: "No repositories yet.", emphasis: false }])
    .mockResolvedValueOnce([
      { text: "Imports open issues from ", emphasis: false },
      { text: "o/r", emphasis: true },
      { text: ".", emphasis: false },
    ])
    .mockResolvedValueOnce([
      { text: "Imports open issues from o/r with bug.", emphasis: false },
    ]);
  render(<SourceCard entry={withLabels} />);
  expect(await screen.findByText("No repositories yet.")).toBeTruthy();
  await addRepository("o/r");
  const summary = await screen.findByTestId("source-readback");
  expect(summary.textContent).toBe("Imports open issues from o/r.");
  expect(within(summary).getByText("o/r").tagName).toBe("STRONG");
  expect(sourcesClient.configurationSummary).toHaveBeenLastCalledWith(
    "github",
    { repositories: ["o/r"] },
    undefined,
  );
  await addLabel("bug");
  expect(
    await screen.findByText("Imports open issues from o/r with bug."),
  ).toBeTruthy();
  expect(sourcesClient.configurationSummary).toHaveBeenLastCalledWith(
    "github",
    { repositories: ["o/r"], labels: ["bug"] },
    undefined,
  );
});

test("the Sync section shows the saved connection's refresh command with a copy button", () => {
  render(
    <SourceCard
      entry={{
        ...entry,
        saved: {
          id: "github-2",
          provider: "github",
          config: { repositories: ["o/r"] },
          account: "octo",
          saved_at: "2026-02-01T00:00:00Z",
        },
      }}
    />,
  );
  const sync = screen.getByRole("region", { name: "Sync" });
  expect(sync.textContent).toContain(
    "Agents can sync without the desktop open",
  );
  expect(sync.textContent).toContain("ticketd source github-2 refresh");
  expect(
    within(sync).getByRole("button", { name: "Copy sync command" }),
  ).toBeTruthy();
  expect(within(sync).getByRole("button", { name: "Sync now" })).toBeTruthy();
});

test("Sync now reports progress, cancels its run, and shows the next successful sync", async () => {
  let rejectRefresh: (error: SourceFailure) => void = () => {};
  vi.mocked(sourcesClient.refresh).mockImplementation(
    (_ticket, _connection, _retry, control) =>
      new Promise((_resolve, reject) => {
        rejectRefresh = reject;
        control?.update({ kind: "started" });
        control?.update({ kind: "progress", completed: 12, total: 30 });
      }),
  );
  vi.mocked(sourcesClient.cancelRefresh).mockResolvedValue(true);
  const sourceCard = (sources: SourceStatus[]) => (
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        sources,
        entries: null,
        intervalSecs: 300,
        openSettings: () => {},
        refreshAll: async () => {},
      }}
    >
      <SourceCard
        entry={{
          ...entry,
          source: {
            ...entry.source,
            provider: "example",
            name: "Example",
          },
          saved: {
            id: "example-2",
            provider: "example",
            config: { repositories: ["o/r"] },
            account: "octo",
            saved_at: "2026-02-01T00:00:00Z",
          },
        }}
      />
    </SourceActivityContext.Provider>
  );
  const view = render(sourceCard([]));
  const sync = within(screen.getByRole("region", { name: "Sync" }));
  fireEvent.click(sync.getByRole("button", { name: "Sync now" }));
  expect(await sync.findByText(/12 of 30/)).toBeTruthy();
  fireEvent.click(sync.getByRole("button", { name: "Cancel sync" }));
  const [, id, , control] = vi.mocked(sourcesClient.refresh).mock.calls[0]!;
  expect(id).toBe("example-2");
  expect(sourcesClient.cancelRefresh).toHaveBeenCalledWith(control?.id);
  await act(async () => {
    rejectRefresh(
      new SourceFailure("refresh_canceled", "source refresh canceled"),
    );
  });
  expect(sync.getByText("Sync canceled")).toBeTruthy();
  expect(sync.getByRole("button", { name: "Sync now" })).toBeTruthy();
  view.rerender(
    sourceCard([
      {
        provider: "example",
        connection_id: "example-2",
        health: "synced",
        last_attempt_at: new Date().toISOString(),
        last_refreshed_at: new Date().toISOString(),
        error: null,
        failing_since: null,
        retry_after: null,
        unavailable_tickets: 0,
        partial_message: null,
      },
    ]),
  );
  expect(sync.getByText(/^Synced/)).toBeTruthy();
  expect(sync.queryByText("Sync canceled")).toBeNull();
});

test("a failed preview is said in the save bar, beside its actions, with no summary in the form", async () => {
  vi.mocked(sourcesClient.preview).mockRejectedValue(
    new SourceFailure("unauthenticated", "GitHub rejected the credential"),
  );
  render(<SourceCard entry={entry} />);
  await addRepository("o/r");
  fireEvent.click(
    within(saveBar()).getByRole("button", { name: "Preview matches" }),
  );
  const alert = await within(saveBar()).findByRole("alert");
  expect(alert.textContent).toContain("Couldn't preview matching issues");
  expect(
    within(screen.getByRole("region", { name: "Discovery" })).queryByRole(
      "alert",
    ),
  ).toBeNull();
  expect(panelStatus()).toBe("Unsaved changes");
});

test("a paused plugin ticket source offers Try again for its saved connection", async () => {
  vi.mocked(sourcesClient.refresh).mockResolvedValue({
    imported: [],
    updated: [],
    unchanged: 0,
    failures: [],
    refreshed_at: new Date().toISOString(),
  });
  render(
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        sources: [],
        pausedProgramConnections: ["beacon-2"],
        entries: null,
        intervalSecs: 300,
        openSettings: () => {},
        refreshAll: async () => {},
      }}
    >
      <SourceCard
        entry={{
          ...beaconSource,
          plugin_name: "Beacon",
          saved: {
            id: "beacon-2",
            provider: beaconSource.source.provider,
            config: {},
            account: "fixture",
            saved_at: "2026-02-01T00:00:00Z",
          },
        }}
      />
    </SourceActivityContext.Provider>,
  );
  const sync = within(screen.getByRole("region", { name: "Sync" }));
  expect(sync.getByText(/Its program stopped repeatedly\./)).toBeTruthy();
  fireEvent.click(sync.getByRole("button", { name: "Try again" }));
  await waitFor(() =>
    expect(sourcesClient.refresh).toHaveBeenCalledWith(
      undefined,
      "beacon-2",
      true,
      expect.any(Object),
    ),
  );
});

test("repeated timeouts switch the Sync button to Retry and unlatch on click", async () => {
  vi.mocked(sourcesClient.refresh).mockResolvedValue({
    imported: [],
    updated: [],
    unchanged: 0,
    failures: [],
    refreshed_at: new Date().toISOString(),
  });
  render(
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        sources: [
          {
            provider: "example",
            connection_id: "example-2",
            health: "unavailable",
            last_attempt_at: new Date().toISOString(),
            last_refreshed_at: null,
            error: {
              code: "extension_timeout_limit",
              message:
                "the source extension timed out three times in a row. Retry to restart it",
            },
            failing_since: new Date().toISOString(),
            retry_after: null,
            unavailable_tickets: 0,
            partial_message: null,
          },
        ],
        entries: null,
        intervalSecs: 300,
        openSettings: () => {},
        refreshAll: async () => {},
      }}
    >
      <SourceCard
        entry={{
          ...entry,
          source: {
            ...entry.source,
            provider: "example",
            name: "Example",
          },
          saved: {
            id: "example-2",
            provider: "example",
            config: { repositories: ["o/r"] },
            account: "octo",
            saved_at: "2026-02-01T00:00:00Z",
          },
        }}
      />
    </SourceActivityContext.Provider>,
  );
  expect(
    screen.getByText("The source extension stopped after repeated timeouts."),
  ).toBeTruthy();
  const sync = within(screen.getByRole("region", { name: "Sync" }));
  expect(sync.queryByRole("button", { name: "Sync now" })).toBeNull();
  fireEvent.click(sync.getByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(sourcesClient.refresh).toHaveBeenCalledWith(
      undefined,
      "example-2",
      true,
      expect.any(Object),
    ),
  );
});

test("an immediate sync timeout-limit failure switches Sync now to Retry before health refreshes", async () => {
  vi.mocked(sourcesClient.refresh)
    .mockRejectedValueOnce(
      new SourceFailure(
        "extension_timeout_limit",
        "the source extension timed out three times in a row. Retry to restart it",
      ),
    )
    .mockResolvedValueOnce({
      imported: [],
      updated: [],
      unchanged: 0,
      failures: [],
      refreshed_at: new Date().toISOString(),
    });
  render(
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        sources: [],
        entries: null,
        intervalSecs: 300,
        openSettings: () => {},
        refreshAll: async () => {},
      }}
    >
      <SourceCard
        entry={{
          ...entry,
          source: {
            ...entry.source,
            provider: "example",
            name: "Example",
          },
          saved: {
            id: "example-2",
            provider: "example",
            config: { repositories: ["o/r"] },
            account: "octo",
            saved_at: "2026-02-01T00:00:00Z",
          },
        }}
      />
    </SourceActivityContext.Provider>,
  );
  const sync = within(screen.getByRole("region", { name: "Sync" }));
  fireEvent.click(sync.getByRole("button", { name: "Sync now" }));
  const alert = await sync.findByRole("alert");
  expect(alert.textContent).toContain(
    "The source extension stopped after repeated timeouts.",
  );
  expect(sync.queryByRole("button", { name: "Sync now" })).toBeNull();
  fireEvent.click(sync.getByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(sourcesClient.refresh).toHaveBeenNthCalledWith(
      2,
      undefined,
      "example-2",
      true,
      expect.any(Object),
    ),
  );
});

test.each([
  ["extension_shutdown_unconfirmed", "Quit and restart ticketd."],
  [
    "extension_approval_retired",
    "Changes from the old program were discarded.",
  ],
])("Sync now explains the embedded %s failure", async (code, advice) => {
  const raw = "RAW-SETTINGS-REFRESH-LIFECYCLE";
  vi.mocked(sourcesClient.refresh).mockResolvedValueOnce({
    imported: [],
    updated: [],
    unchanged: 0,
    failures: [
      {
        provider: "github",
        reference: null,
        code,
        message: raw,
        scope: "source",
      },
    ],
    refreshed_at: "2026-02-02T00:00:00Z",
  });
  render(<SourceCard entry={savedRepositories} />);
  const sync = within(screen.getByRole("region", { name: "Sync" }));
  fireEvent.click(sync.getByRole("button", { name: "Sync now" }));
  const failure = await sync.findByRole("alert");
  expect(failure.textContent).toContain(advice);
  expect(failure.textContent).not.toContain("Check the connection");
  expect(failure.textContent).not.toContain(raw);
  expect(sync.queryByRole("button", { name: "Retry" })).toBeNull();
  fireEvent.click(sync.getByRole("button", { name: "Details" }));
  expect(screen.getByText(raw)).toBeTruthy();
});

test.each([
  ["behind the save bar", 540, 440, true],
  ["with only Details covered", 500, 400, true],
  ["already visible", 400, 300, false],
  ["after scrolling away", 680, 580, false],
] as const)(
  "Sync now reports a failure %s",
  async (_, top, actionTop, reveal) => {
    vi.mocked(sourcesClient.refresh).mockRejectedValueOnce({
      code: "extension_approval_retired",
      message: "Source removed",
    });
    const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
    render(<SourceCard entry={savedRepositories} />);
    const sync = within(screen.getByRole("region", { name: "Sync" }));
    const footer = screen.getByRole("region", { name: "Save changes" });
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(
      function (this: Element) {
        if (
          this.classList.contains("settings-list-row") &&
          this.querySelector('[role="alert"]')
        )
          return new DOMRect(0, top, 240, 88);
        const y =
          this === footer
            ? 550
            : this.getAttribute("role") === "alert"
              ? top
              : actionTop;
        return new DOMRect(0, y, 240, 36);
      },
    );
    fireEvent.click(sync.getByRole("button", { name: "Sync now" }));
    const alert = await sync.findByRole("alert");
    expect(alert.textContent).toContain(
      "Changes from the old program were discarded",
    );
    expect(
      scroll.mock.instances.some(
        (target) => target instanceof Element && target.contains(alert),
      ),
    ).toBe(reveal);
  },
);

test("LinkRepositoryProjectDialog waits 300 ms before showing Loading projects", async () => {
  vi.useFakeTimers();
  try {
    let resolveProjects!: (value: unknown) => void;
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === "list_projects")
        return new Promise((resolve) => {
          resolveProjects = resolve;
        });
      throw new Error(`Unexpected command ${command}`);
    });
    vi.mocked(sourcesClient.repositoryRoutes).mockResolvedValue(
      repositoryRoutes,
    );
    render(<SourceCardWithProjectReview />);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.click(
      screen.getByRole("button", { name: "Link to project for other/repo" }),
    );
    act(() => void vi.advanceTimersByTime(299));
    expect(screen.queryByText("Loading projects…")).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    expect(screen.getByText("Loading projects…")).toBeTruthy();

    await act(async () => {
      resolveProjects([]);
    });
    expect(screen.queryByText("Loading projects…")).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});

test("a delayed source shows its pause time beside Sync now and clears it once past or synced", async () => {
  const future = new Date(Date.now() + 25 * 60_000).toISOString();
  const past = new Date(Date.now() - 60_000).toISOString();
  const expectedTime = formatTime(new Date(future));
  const card = (status: SourceStatus) => (
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        sources: [status],
        entries: null,
        intervalSecs: 300,
        openSettings: () => {},
        refreshAll: async () => {},
      }}
    >
      <SourceCard
        entry={{
          ...entry,
          source: {
            ...entry.source,
            provider: "example",
            name: "Example",
          },
          saved: {
            id: "example-2",
            provider: "example",
            config: { repositories: ["o/r"] },
            account: "octo",
            saved_at: "2026-02-01T00:00:00Z",
          },
        }}
      />
    </SourceActivityContext.Provider>
  );

  const delayed: SourceStatus = {
    provider: "example",
    connection_id: "example-2",
    health: "delayed",
    last_attempt_at: new Date().toISOString(),
    last_refreshed_at: new Date(Date.now() - 4 * 60_000).toISOString(),
    error: {
      code: "rate_limited",
      message: "the source is rate limiting requests; retry in 1500 seconds",
    },
    failing_since: new Date().toISOString(),
    retry_after: future,
    unavailable_tickets: 0,
    partial_message: null,
  };
  const view = render(card(delayed));

  const connection = within(screen.getByRole("region", { name: "Connection" }));
  expect(connection.getByText("Example sync is delayed")).toBeTruthy();
  expect(
    connection.getByText(
      `The service asked ticketd to slow down. Automatic sync is paused until ${expectedTime}.`,
    ),
  ).toBeTruthy();

  const sync = within(screen.getByRole("region", { name: "Sync" }));
  expect(
    sync.getByText(
      new RegExp(
        `Paused until ${expectedTime.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\. Select Sync now to retry immediately and clear the pause on success\\.`,
      ),
    ),
  ).toBeTruthy();
  expect(sync.getByRole("button", { name: "Sync now" })).toBeTruthy();

  // A signed-out or unavailable source with a future retry_after hides the pause text.
  view.rerender(
    card({
      ...delayed,
      health: "unavailable",
      error: { code: "unauthenticated", message: "Token expired" },
    }),
  );
  expect(screen.queryByText(/Paused until/)).toBeNull();
  expect(sync.getByText(/every 5 minutes while it is open/)).toBeTruthy();

  view.rerender(
    card({
      ...delayed,
      health: "unavailable",
      error: { code: "unavailable", message: "Gateway timeout" },
    }),
  );
  expect(screen.queryByText(/Paused until/)).toBeNull();
  expect(sync.getByText(/every 5 minutes while it is open/)).toBeTruthy();

  // Once the deadline has elapsed, the pause wording disappears.
  view.rerender(card({ ...delayed, retry_after: past }));
  expect(screen.queryByText(/Paused until/)).toBeNull();
  expect(
    connection.getByText(
      "The service asked ticketd to slow down. Wait a moment.",
    ),
  ).toBeTruthy();

  // Once a manual sync succeeds and clears retry_after, the delayed row clears too.
  view.rerender(
    card({
      ...delayed,
      health: "synced",
      error: null,
      failing_since: null,
      retry_after: null,
    }),
  );
  expect(screen.queryByText(/Paused until/)).toBeNull();
  expect(connection.queryByText("Example sync is delayed")).toBeNull();
  expect(sync.getByText(/every 5 minutes while it is open/)).toBeTruthy();
});

function collidingSources(kind: "linked" | "installed") {
  const boardSchema = {
    fields: [
      {
        key: "board",
        label: "Board",
        required: true,
        type: "text" as const,
      },
    ],
  };
  const desk: SourceEntry = {
    source: {
      provider: "desk",
      name: "Desk",
      contract_version: 2,
      capabilities: ["discover", "fetch"],
      schema: boardSchema,
      presentation: {
        sign_in: {},
        fields: {},
        hosts: [],
        target: {
          field: "board",
          label: "Board",
          example: "Inbox",
          choose: "Choose a board",
          add: "Enter a board",
        },
      },
    },
    saved: {
      id: "desk-2",
      name: "Desk Studio",
      provider: "desk",
      account: "studio",
      config: { board: "Existing" },
      saved_at: "2026-01-01T00:00:00Z",
    },
    next_id: "desk-3",
  };
  const deskNext: SourceEntry = {
    source: {
      ...desk.source,
      provider: "desk-2",
      name: "Desk Next",
    },
    saved: null,
    next_id: "desk-2-2",
    development: kind === "linked",
    extension: {
      id: "desk-2",
      version: "0.1.0",
      path: "/ext/desk-2",
      development: kind === "linked",
      hosts: [],
      command: "node index.js",
      stopped: false,
      bundled: false,
      approval_revision: "desk-approval",
    },
  };
  return { desk, deskNext };
}

function CollidingSettingsHarness({
  initialEntries,
}: {
  initialEntries: SourceEntry[];
}) {
  const [selected, setSelected] = useState<string>("ticket-sources");
  const [entries, setEntries] = useState(initialEntries);
  return (
    <SourceActivityContext.Provider
      value={{
        refreshing: false,
        sources: [],
        entries,
        github: null,
        intervalSecs: null,
        openSettings: () => {},
        refreshAll: async () => {},
      }}
    >
      <SettingsView
        selected={selected as never}
        onSelect={(page) => setSelected(page)}
        onRestore={async () => {}}
        onSourcesChanged={async (added) => {
          if (added?.saved?.id) {
            setEntries((current) => [
              ...current.filter(
                ({ source, saved }) =>
                  source.provider !== added.source.provider ||
                  (saved && saved.id !== added.saved?.id),
              ),
              added,
            ]);
          }
          await new Promise(() => {});
        }}
      />
    </SourceActivityContext.Provider>
  );
}

test.each(["linked", "installed"] as const)(
  "a colliding %s provider ID opens one page, checks only that provider, and saves to its own connection",
  async (kind) => {
    const { desk, deskNext } = collidingSources(kind);
    const addedSource = {
      id: "desk-2-2",
      name: "Desk Next",
      provider: "desk-2",
      account: "studio",
      config: { board: "Inbox" },
      saved_at: "2026-02-01T00:00:00Z",
    };
    const nextPreview: DiscoveryPreview = {
      ...preview,
      provider: "desk-2",
      account: "studio",
    };
    vi.mocked(sourcesClient.preview).mockResolvedValue(nextPreview);
    vi.mocked(sourcesClient.add).mockResolvedValue({
      source: addedSource,
      preview: nextPreview,
    });
    vi.mocked(sourcesClient.save).mockResolvedValue({
      source: {
        ...desk.saved!,
        config: { board: "Updated" },
      },
      preview: { ...preview, provider: "desk", account: "studio" },
    });

    const first = render(
      <CollidingSettingsHarness initialEntries={[desk, deskNext]} />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Open Desk Next" }));
    await waitFor(() =>
      expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1),
    );
    expect(
      screen.getByRole("heading", { level: 1, name: "Desk Next" }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("heading", { level: 1, name: "Desk Studio" }),
    ).toBeNull();
    if (kind === "installed") {
      expect(sourcesClient.checkConnection).not.toHaveBeenCalled();
      fireEvent.click(screen.getByRole("button", { name: "Add a connection" }));
    }
    await waitFor(() =>
      expect(sourcesClient.checkConnection).toHaveBeenCalled(),
    );
    expect(
      vi
        .mocked(sourcesClient.checkConnection)
        .mock.calls.every(([provider]) => provider === "desk-2"),
    ).toBe(true);
    fireEvent.change(screen.getByLabelText(/^Board/), {
      target: { value: "Inbox" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
    await screen.findByRole("region", { name: "Preview" });
    expect(sourcesClient.preview).toHaveBeenCalledWith(
      "desk-2",
      { board: "Inbox" },
      kind === "installed" ? "desk-2-2" : undefined,
      "desk-approval",
      undefined,
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: kind === "installed" ? "Add connection" : "Save",
      }),
    );
    await waitFor(() =>
      expect(sourcesClient.add).toHaveBeenCalledWith(
        "desk-2",
        "desk-2-2",
        "Desk Next",
        { board: "Inbox" },
        "desk-approval",
        undefined,
      ),
    );
    expect(sourcesClient.save).not.toHaveBeenCalled();
    expect(
      await screen.findByRole("button", { name: "Rename Desk Next" }),
    ).toBeTruthy();
    expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
    first.unmount();

    vi.clearAllMocks();
    vi.mocked(sourcesClient.checkConnection).mockResolvedValue({
      account: "studio",
    });
    vi.mocked(sourcesClient.preview).mockResolvedValue({
      ...preview,
      provider: "desk",
      account: "studio",
    });
    vi.mocked(sourcesClient.save).mockResolvedValue({
      source: { ...desk.saved!, config: { board: "Updated" } },
      preview: { ...preview, provider: "desk", account: "studio" },
    });
    render(<CollidingSettingsHarness initialEntries={[desk, deskNext]} />);
    fireEvent.click(screen.getByRole("button", { name: "Open Desk Studio" }));
    await waitFor(() =>
      expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1),
    );
    expect(
      screen.getByRole("heading", { level: 1, name: "Desk Studio" }),
    ).toBeTruthy();
    expect(
      screen.queryByRole("heading", { level: 1, name: "Desk Next" }),
    ).toBeNull();
    await waitFor(() =>
      expect(sourcesClient.checkConnection).toHaveBeenCalled(),
    );
    expect(
      vi
        .mocked(sourcesClient.checkConnection)
        .mock.calls.every(([provider]) => provider === "desk"),
    ).toBe(true);

    // Editing the existing desk-2 connection still saves to desk/desk-2.
    fireEvent.change(screen.getByLabelText(/^Board/), {
      target: { value: "Updated" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
    await screen.findByRole("region", { name: "Preview" });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(sourcesClient.save).toHaveBeenCalledWith(
        "desk",
        { board: "Updated" },
        "desk-2",
        undefined,
      ),
    );

    // Add another on Desk Studio still adds desk-3 for provider desk.
    vi.mocked(sourcesClient.add).mockResolvedValue({
      source: {
        id: "desk-3",
        name: "Desk Third",
        provider: "desk",
        account: "studio",
        config: { board: "Third" },
        saved_at: "2026-02-01T00:00:00Z",
      },
      preview: { ...preview, provider: "desk", account: "studio" },
    });
    fireEvent.click(
      screen.getByRole("button", { name: "Add another Desk connection" }),
    );
    fireEvent.change(screen.getByLabelText("Connection name"), {
      target: { value: "Desk Third" },
    });
    fireEvent.change(screen.getByLabelText(/^Board/), {
      target: { value: "Third" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
    await screen.findByRole("region", { name: "Preview" });
    fireEvent.click(screen.getByRole("button", { name: "Add connection" }));
    await waitFor(() =>
      expect(sourcesClient.add).toHaveBeenCalledWith(
        "desk",
        "desk-3",
        "Desk Third",
        { board: "Third" },
        undefined,
        undefined,
      ),
    );
    expect(
      await screen.findByRole("button", { name: "Rename Desk Third" }),
    ).toBeTruthy();
  },
);
