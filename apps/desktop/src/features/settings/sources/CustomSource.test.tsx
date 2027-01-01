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
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { SourcePage } from "@/features/settings/pages/SourcePage";
import { SourcesPage } from "@/features/settings/pages/SourcesPage";
import { SourceActivityContext } from "@/features/tickets/source-activity";
import {
  SourceFailure,
  sourcesClient,
  type ExtensionConsent,
  type SourceEntry,
} from "@/lib/api/sources";
import { workspaceClient } from "@/lib/api/workspace";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
Element.prototype.scrollIntoView ??= () => {};
vi.mock("@/lib/api/sources", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api/sources")>()),
  sourcesClient: {
    list: vi.fn(),
    checkConnection: vi.fn(),
    configurationSummary: vi.fn(),
    pluginSignIn: vi.fn(),
    repositoryRoutes: vi.fn(),
    options: vi.fn(),
    preview: vi.fn(),
    save: vi.fn(),
    add: vi.fn(),
    signIn: vi.fn(),
    rename: vi.fn(),
    remove: vi.fn(),
    refresh: vi.fn(),
    cancelRefresh: vi.fn(),
    prepareExtension: vi.fn(),
    addExtension: vi.fn(),
    cancelExtension: vi.fn(),
    removeExtension: vi.fn(),
  },
}));

const extension = {
  id: "jira",
  version: "0.3.1",
  path: "/registry/.source-package-jira.1/package",
  development: false,
  hosts: ["sam-team.atlassian.net", "api.atlassian.com"],
  command: "node dist/index.js",
  origin: "/Users/sam/Downloads/ticketd-jira",
  stopped: false,
  bundled: false,
  approval_revision: "jira-approval-a",
};
const consent: ExtensionConsent = {
  token: "token-1",
  extension,
  executable: "/usr/local/bin/node",
  args: ["dist/index.js", "two words", ""],
  saved_keys: ["Work Jira"],
};
const jira: SourceEntry = {
  source: {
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
      hosts: ["sam-team.atlassian.net"],
      target: {
        field: "projects",
        label: "Project",
        example: "WEB",
        choose: "Choose a project",
        add: "Add a project",
      },
    },
  },
  saved: null,
  next_id: "jira",
  extension,
};
const stopped: SourceEntry = {
  ...jira,
  unavailable: true,
  extension: { ...extension, stopped: true },
};

function failure(code: string, message: string) {
  return new SourceFailure(code as never, message);
}

beforeEach(() => {
  vi.spyOn(workspaceClient, "chooseFolder").mockResolvedValue(
    "/Users/sam/Downloads/ticketd-jira",
  );
  vi.mocked(sourcesClient.cancelExtension).mockResolvedValue(undefined);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.clearAllMocks();
});

function context(
  entries: SourceEntry[],
  readCatalog: () => number = vi.fn(() => 1),
) {
  return {
    refreshing: false,
    sources: [],
    entries,
    github: null,
    readCatalog,
    intervalSecs: null,
    openSettings: () => {},
    refreshAll: async () => {},
  };
}

function showTable(entries: SourceEntry[] = []) {
  const onOpen = vi.fn();
  const readCatalog = vi.fn(() => 1);
  render(
    <SourceActivityContext.Provider value={context(entries, readCatalog)}>
      <SourcesPage onOpen={onOpen} />
    </SourceActivityContext.Provider>,
  );
  return { onOpen, readCatalog };
}

async function pickFolder() {
  fireEvent.click(screen.getByRole("button", { name: "Add a custom source" }));
}

test("the add row names what a custom source is and picks a folder with the system dialog", async () => {
  vi.mocked(sourcesClient.prepareExtension).mockResolvedValue(consent);
  showTable();
  expect(
    screen.getByText("Choose a folder containing a ticket source extension."),
  ).toBeTruthy();
  await pickFolder();
  await screen.findByRole("dialog");
  expect(workspaceClient.chooseFolder).toHaveBeenCalledOnce();
  expect(sourcesClient.prepareExtension).toHaveBeenCalledWith(
    "/Users/sam/Downloads/ticketd-jira",
  );
});

test("the consent says what it costs first, then the facts, and adds nothing until approved", async () => {
  vi.mocked(sourcesClient.prepareExtension).mockResolvedValue(consent);
  showTable();
  await pickFolder();
  const dialog = await screen.findByRole("dialog", {
    name: "Add Jira as a ticket source?",
  });
  const text = dialog.textContent ?? "";
  const consequence = text.indexOf(
    "It runs on this computer as you, with access to your files and the network.",
  );
  expect(consequence).toBeGreaterThan(-1);
  const facts = within(dialog)
    .getAllByRole("term")
    .map((term) => term.textContent);
  expect(facts).toEqual([
    "Source",
    "Runs",
    "Connects to",
    "From",
    "Runs in",
    "Saved key",
  ]);
  expect(text.indexOf("Source")).toBeGreaterThan(consequence);
  expect(within(dialog).getByText("jira 0.3.1")).toBeTruthy();
  expect(
    within(dialog).getByText(
      '/usr/local/bin/node dist/index.js "two words" ""',
    ),
  ).toBeTruthy();
  expect(within(dialog).getByText(extension.path)).toBeTruthy();
  expect(
    within(dialog).getByText("Gets the one you saved for Work Jira"),
  ).toBeTruthy();
  expect(
    within(dialog).getByText("sam-team.atlassian.net, api.atlassian.com"),
  ).toBeTruthy();
  expect(
    within(dialog).getByText("/Users/sam/Downloads/ticketd-jira"),
  ).toBeTruthy();
  expect(within(dialog).getByText("Add only programs you trust.")).toBeTruthy();
  expect(sourcesClient.addExtension).not.toHaveBeenCalled();

  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(sourcesClient.cancelExtension).toHaveBeenCalledWith("token-1");
  expect(sourcesClient.addExtension).not.toHaveBeenCalled();
});

test("adding approves exactly what was shown, then opens the new source's page", async () => {
  vi.mocked(sourcesClient.prepareExtension).mockResolvedValue(consent);
  vi.mocked(sourcesClient.addExtension).mockResolvedValue(extension);
  const { onOpen, readCatalog } = showTable([jira]);
  await pickFolder();
  fireEvent.click(
    within(await screen.findByRole("dialog")).getByRole("button", {
      name: "Add source",
    }),
  );
  await waitFor(() =>
    expect(onOpen).toHaveBeenCalledWith("source-provider:jira"),
  );
  expect(sourcesClient.addExtension).toHaveBeenCalledWith("token-1");
  expect(readCatalog).toHaveBeenCalled();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a failed add keeps the dialog open and says so", async () => {
  vi.mocked(sourcesClient.prepareExtension).mockResolvedValue(consent);
  vi.mocked(sourcesClient.addExtension).mockRejectedValue(
    failure("protocol", "the extension did not answer its handshake"),
  );
  const { onOpen } = showTable();
  await pickFolder();
  const dialog = await screen.findByRole("dialog");
  fireEvent.click(within(dialog).getByRole("button", { name: "Add source" }));
  await within(screen.getByRole("dialog")).findByRole("alert");
  expect(onOpen).not.toHaveBeenCalled();
});

test.each([
  ["no_manifest", "This folder has no ticketd-source.json"],
  ["needs_newer_ticketd", "It needs a newer ticketd"],
  ["not_a_folder", "This isn't a folder"],
  [
    "invalid_manifest",
    "ticketd-source.json can't be used: the manifest needs a version",
  ],
])(
  "a folder that can't be added (%s) says why and never opens the dialog",
  async (code, message) => {
    vi.mocked(sourcesClient.prepareExtension).mockRejectedValue(
      failure(code, message),
    );
    showTable();
    await pickFolder();
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toBe(message);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(sourcesClient.addExtension).not.toHaveBeenCalled();
  },
);

test("closing the folder chooser changes nothing", async () => {
  vi.mocked(workspaceClient.chooseFolder).mockResolvedValue(null);
  showTable();
  await pickFolder();
  await waitFor(() => expect(workspaceClient.chooseFolder).toHaveBeenCalled());
  expect(sourcesClient.prepareExtension).not.toHaveBeenCalled();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByRole("dialog")).toBeNull();
});

function showSource(initial: SourceEntry) {
  const onBack = vi.fn();
  const onChanged = vi.fn(async () => {});
  const onOpen = vi.fn();
  const readCatalog = vi.fn(() => 1);
  const page = (entry: SourceEntry) => (
    <StatusLineRegion inside>
      <SourceActivityContext.Provider value={context([entry], readCatalog)}>
        <SourcePage
          entry={entry}
          active
          onBack={onBack}
          onChanged={onChanged}
          onOpen={onOpen}
        />
      </SourceActivityContext.Provider>
    </StatusLineRegion>
  );
  const view = render(page(initial));
  return {
    onBack,
    onChanged,
    onOpen,
    readCatalog,
    update: (entry: SourceEntry) => view.rerender(page(entry)),
  };
}

test("a source that names its items says them where it said issues", () => {
  showSource({
    ...jira,
    source: {
      ...jira.source,
      presentation: {
        ...jira.source.presentation!,
        item_name: { one: "case", many: "cases" },
      },
    },
  });
  expect(
    screen.getByText("Your Jira cases arrive as tickets. Edit them in Jira."),
  ).toBeTruthy();
});

test("an added source opens as Custom, not connected yet, with its program", async () => {
  showSource(jira);
  expect(screen.getByRole("heading", { level: 1, name: "Jira" })).toBeTruthy();
  expect(screen.getByText("Custom")).toBeTruthy();
  expect(
    screen.getByText("Your Jira issues arrive as tickets. Edit them in Jira."),
  ).toBeTruthy();
  expect(screen.getByText("Not connected yet")).toBeTruthy();
  expect(
    screen.getByText(
      "Sign in with a Jira API token, then choose the projects that come in.",
    ),
  ).toBeTruthy();
  expect(screen.getByRole("button", { name: "Add a connection" })).toBeTruthy();
  const program = screen
    .getByRole("heading", { level: 2, name: "Program" })
    .closest("section")!;
  expect(
    within(program)
      .getAllByRole("term")
      .map((term) => term.textContent),
  ).toEqual(["Source", "Runs", "Connects to", "Added from"]);
  expect(within(program).getByText("jira 0.3.1")).toBeTruthy();
  expect(
    within(program).getByText(
      "ticketd stops it if its files change, until you add it again.",
    ),
  ).toBeTruthy();
  expect(within(program).queryByText("Add again…")).toBeNull();
  expect(
    within(program).getByRole("button", { name: "Remove source…" }),
  ).toBeTruthy();
});

test("Add a connection opens the program's own form, and a saved connection opens its page", async () => {
  vi.mocked(sourcesClient.configurationSummary).mockResolvedValue([]);
  const { onChanged, onOpen } = showSource(jira);
  fireEvent.click(screen.getByRole("button", { name: "Add a connection" }));
  expect(
    await screen.findByRole("heading", { name: "Add Jira connection" }),
  ).toBeTruthy();
  expect(screen.getByLabelText("Connection name")).toBeTruthy();
  expect(onChanged).not.toHaveBeenCalled();
  expect(onOpen).not.toHaveBeenCalled();
});

test("the saved plugin sign-in lookup can be retried without losing a manual draft", async () => {
  vi.mocked(sourcesClient.pluginSignIn)
    .mockRejectedValueOnce({ code: "failed", message: "Fixture read failed" })
    .mockResolvedValueOnce({
      id: "plugin:fixtures:jira",
      name: "Jira plugin",
      account: "Sam",
      settings: {},
      secret_fields: ["token"],
      revision: "c51bc34e-646a-4e83-a4cd-58832b1f2d07",
      approval: "jira-approval-a",
    });
  showSource({ ...jira, plugin_approval_revision: "jira-approval-a" });
  fireEvent.click(screen.getByRole("button", { name: "Add a connection" }));
  const token = screen.getByLabelText<HTMLInputElement>(/^API token/);
  fireEvent.change(token, { target: { value: "fixture-token" } });
  const failure = within(await screen.findByRole("alert"));
  fireEvent.click(failure.getByRole("button", { name: "Retry" }));
  expect(
    await screen.findByRole("button", { name: "Use this sign-in" }),
  ).toBeTruthy();
  expect(token.value).toBe("fixture-token");
});

test("a retired first save explains how to retry and preserves the connection draft", async () => {
  const preview = {
    provider: "jira",
    account: "Sam",
    matched: 0,
    complete: true,
    issues: [],
  };
  vi.mocked(sourcesClient.checkConnection).mockResolvedValue({
    account: "Sam",
  });
  vi.mocked(sourcesClient.configurationSummary).mockResolvedValue([]);
  vi.mocked(sourcesClient.preview).mockResolvedValue(preview);
  vi.mocked(sourcesClient.add)
    .mockRejectedValueOnce({
      code: "extension_approval_retired",
      message: "the retired approval did not save",
    })
    .mockResolvedValueOnce({
      source: {
        id: "jira",
        provider: "jira",
        account: "Sam",
        name: "Jira",
        config: {},
        saved_at: "2026-01-01T00:00:00Z",
      },
      preview,
    });
  const { onOpen, readCatalog, update } = showSource(jira);
  fireEvent.click(screen.getByRole("button", { name: "Add a connection" }));
  fireEvent.change(screen.getByLabelText(/^API token/), {
    target: { value: "fixture-token" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  await screen.findByRole("region", { name: "Preview" });
  const bar = within(screen.getByRole("region", { name: "Save changes" }));
  fireEvent.click(bar.getByRole("button", { name: "Add connection" }));

  const warning = await bar.findByRole("alert");
  expect(warning.textContent).toContain("This source was removed or replaced");
  expect(warning.textContent).toContain("Try again with the current program");
  expect(onOpen).not.toHaveBeenCalled();
  expect(sourcesClient.preview).toHaveBeenCalledWith(
    "jira",
    { token: "fixture-token" },
    "jira",
    "jira-approval-a",
    undefined,
  );
  expect(sourcesClient.add).toHaveBeenNthCalledWith(
    1,
    "jira",
    "jira",
    "Jira",
    { token: "fixture-token" },
    "jira-approval-a",
    undefined,
  );
  expect(readCatalog).toHaveBeenCalled();
  expect(bar.getByRole("button", { name: "Add connection" })).toHaveProperty(
    "disabled",
    true,
  );
  update({
    ...jira,
    extension: { ...extension, approval_revision: "jira-approval-b" },
  });
  expect(screen.queryByText("Signed in as Sam")).toBeNull();
  expect(screen.getByText("Check needed")).toBeTruthy();
  expect(bar.getByRole("button", { name: "Add connection" })).toHaveProperty(
    "disabled",
    true,
  );
  fireEvent.click(screen.getByRole("button", { name: "Preview matches" }));
  await screen.findByRole("region", { name: "Preview" });
  expect(sourcesClient.preview).toHaveBeenLastCalledWith(
    "jira",
    { token: "fixture-token" },
    "jira",
    "jira-approval-b",
    undefined,
  );
  fireEvent.click(bar.getByRole("button", { name: "Add connection" }));
  await waitFor(() => expect(onOpen).toHaveBeenCalledWith("source-jira"));
  expect(sourcesClient.add).toHaveBeenNthCalledWith(
    2,
    "jira",
    "jira",
    "Jira",
    {
      token: "fixture-token",
    },
    "jira-approval-b",
    undefined,
  );
});

test("a source whose files changed shows it stopped and adds again with the consent", async () => {
  vi.mocked(sourcesClient.prepareExtension).mockResolvedValue({
    ...consent,
    token: "token-2",
  });
  vi.mocked(sourcesClient.addExtension).mockResolvedValue(extension);
  const { readCatalog } = showSource(stopped);
  expect(
    screen.getByText(
      "Its files changed, so ticketd stopped it. It stays stopped until you add it again.",
    ),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Add again…" }));
  const dialog = await screen.findByRole("dialog", {
    name: "Add Jira as a ticket source?",
  });
  expect(sourcesClient.addExtension).not.toHaveBeenCalled();
  fireEvent.click(within(dialog).getByRole("button", { name: "Add source" }));
  await waitFor(() =>
    expect(sourcesClient.addExtension).toHaveBeenCalledWith("token-2"),
  );
  await waitFor(() => expect(readCatalog).toHaveBeenCalled());
});

test("an unconfirmed shutdown after replacement refreshes the catalog without offering to submit the consumed approval again", async () => {
  vi.mocked(sourcesClient.prepareExtension).mockResolvedValue(consent);
  vi.mocked(sourcesClient.addExtension).mockRejectedValue({
    code: "extension_registration_changed",
    message: "shutdown deadline elapsed",
  });
  const { readCatalog } = showSource(stopped);
  fireEvent.click(screen.getByRole("button", { name: "Add again…" }));
  fireEvent.click(
    within(await screen.findByRole("dialog")).getByRole("button", {
      name: "Add source",
    }),
  );

  const warning = await screen.findByRole("alert");
  expect(warning.textContent).toContain("Source replaced.");
  expect(warning.textContent).toContain("Connections and Tickets kept.");
  expect(warning.textContent).toContain(
    "The old program may still be running.",
  );
  expect(warning.textContent).toContain("Quit and restart ticketd");
  expect(readCatalog).toHaveBeenCalled();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByText("shutdown deadline elapsed")).toBeNull();
  fireEvent.click(within(warning).getByRole("button", { name: "Details" }));
  expect(screen.getByText("shutdown deadline elapsed")).toBeTruthy();
  expect(sourcesClient.addExtension).toHaveBeenCalledOnce();
});

test("adding again refuses the folder of another source", async () => {
  vi.mocked(sourcesClient.prepareExtension).mockResolvedValue({
    ...consent,
    extension: { ...extension, id: "linear-ish" },
  });
  showSource(stopped);
  fireEvent.click(screen.getByRole("button", { name: "Add again…" }));
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("linear-ish, not jira");
  expect(alert.parentElement?.textContent).toContain(
    "again. This folder is linear-ish",
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(sourcesClient.cancelExtension).toHaveBeenCalledWith("token-1");
});

test("an undismissed wrong folder can be canceled again from the source page", async () => {
  vi.mocked(sourcesClient.prepareExtension).mockResolvedValue({
    ...consent,
    extension: { ...extension, id: "other" },
  });
  vi.mocked(sourcesClient.cancelExtension).mockRejectedValueOnce(
    new Error("bridge failed"),
  );
  showSource(stopped);
  fireEvent.click(screen.getByRole("button", { name: "Add again…" }));
  await screen.findByText(/This folder is other/);
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(sourcesClient.cancelExtension).toHaveBeenCalledTimes(2),
  );
  expect(sourcesClient.addExtension).not.toHaveBeenCalled();
});

test("dismissing a failed cancellation and leaving Settings still releases the wrong folder", async () => {
  vi.mocked(sourcesClient.prepareExtension)
    .mockResolvedValueOnce({
      ...consent,
      extension: { ...extension, id: "other" },
    })
    .mockResolvedValueOnce({ ...consent, token: "token-2" });
  vi.mocked(sourcesClient.cancelExtension)
    .mockRejectedValueOnce(new Error("bridge failed"))
    .mockRejectedValueOnce(new Error("still unavailable"));
  showSource(stopped);
  vi.useFakeTimers();
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Add again…" }));
  });
  fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
  cleanup();
  await vi.advanceTimersByTimeAsync(60_000);
  expect(vi.mocked(sourcesClient.cancelExtension).mock.calls).toEqual([
    ["token-1"],
    ["token-1"],
    ["token-1"],
  ]);
  vi.useRealTimers();

  showSource(stopped);
  fireEvent.click(screen.getByRole("button", { name: "Add again…" }));
  expect(
    await screen.findByRole("dialog", { name: "Add Jira as a ticket source?" }),
  ).toBeTruthy();
  expect(sourcesClient.addExtension).not.toHaveBeenCalled();
});

test("removing a source asks first and returns to the table", async () => {
  vi.mocked(sourcesClient.removeExtension).mockResolvedValue(undefined);
  const { onBack, onChanged } = showSource(jira);
  fireEvent.click(screen.getByRole("button", { name: "Remove source…" }));
  const dialog = screen.getByRole("dialog", { name: "Remove Jira?" });
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  expect(sourcesClient.removeExtension).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Remove source…" }));
  fireEvent.click(
    within(screen.getByRole("dialog")).getByRole("button", {
      name: "Remove source",
    }),
  );
  await waitFor(() => expect(onBack).toHaveBeenCalled());
  expect(sourcesClient.removeExtension).toHaveBeenCalledWith(
    "jira",
    extension.approval_revision,
  );
  expect(onChanged).toHaveBeenCalled();
});

test("confirmation stays bound to the reviewed program after another process replaces it", async () => {
  vi.mocked(sourcesClient.removeExtension).mockRejectedValueOnce({
    code: "extension_approval_retired",
    message: "the original approval retired",
  });
  const { onBack, readCatalog, update } = showSource(jira);
  fireEvent.click(screen.getByRole("button", { name: "Remove source…" }));
  update({
    ...jira,
    extension: { ...extension, approval_revision: "jira-approval-b" },
  });
  fireEvent.click(
    within(screen.getByRole("dialog")).getByRole("button", {
      name: "Remove source",
    }),
  );
  expect(sourcesClient.removeExtension).toHaveBeenCalledExactlyOnceWith(
    "jira",
    "jira-approval-a",
  );
  await waitFor(() => expect(onBack).toHaveBeenCalledOnce());
  expect(readCatalog).toHaveBeenCalled();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain(
    "Nothing was removed.",
  );
  expect(screen.queryByText("the original approval retired")).toBeNull();
});

test("an unconfirmed shutdown after removal refreshes the catalog and directs the person to restart", async () => {
  vi.mocked(sourcesClient.removeExtension).mockRejectedValue({
    code: "extension_registration_changed",
    message: "shutdown deadline elapsed",
  });
  const { onBack, readCatalog } = showSource(jira);
  fireEvent.click(screen.getByRole("button", { name: "Remove source…" }));
  fireEvent.click(
    within(screen.getByRole("dialog")).getByRole("button", {
      name: "Remove source",
    }),
  );

  const warning = await screen.findByRole("alert");
  expect(warning.textContent).toContain("Source removed.");
  expect(warning.textContent).toContain("Connections and Tickets kept.");
  expect(warning.textContent).toContain(
    "The old program may still be running.",
  );
  expect(warning.textContent).toContain("Quit and restart ticketd");
  expect(readCatalog).toHaveBeenCalled();
  await waitFor(() => expect(onBack).toHaveBeenCalled());
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByText("shutdown deadline elapsed")).toBeNull();
  fireEvent.click(within(warning).getByRole("button", { name: "Details" }));
  expect(screen.getByText("shutdown deadline elapsed")).toBeTruthy();
  expect(sourcesClient.removeExtension).toHaveBeenCalledOnce();
  expect(warning.textContent).not.toContain("shutdown deadline elapsed");
});

test("a transport failure during removal keeps the confirmation open with generic guidance", async () => {
  vi.mocked(sourcesClient.removeExtension).mockRejectedValue({
    code: "unavailable",
    message: "opaque transport diagnostic",
  });
  const { onBack, readCatalog } = showSource(jira);
  fireEvent.click(screen.getByRole("button", { name: "Remove source…" }));
  const dialog = screen.getByRole("dialog");
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Remove source" }),
  );

  const warning = await within(dialog).findByRole("alert");
  expect(warning.textContent).toContain("Check the connection.");
  expect(warning.textContent).not.toContain("opaque transport diagnostic");
  expect(readCatalog).not.toHaveBeenCalled();
  expect(onBack).not.toHaveBeenCalled();
});

test("adding a custom source whose provider ID collides with a saved connection opens the unsaved provider page", async () => {
  const existing: SourceEntry = {
    ...jira,
    source: { ...jira.source, provider: "desk", name: "Desk" },
    saved: {
      id: "desk-2",
      name: "Desk Studio",
      provider: "desk",
      account: "studio",
      config: {},
      saved_at: "2026-01-01T00:00:00Z",
    },
    extension: undefined,
  };
  const colliding: SourceEntry = {
    ...jira,
    source: { ...jira.source, provider: "desk-2", name: "Desk Next" },
    saved: null,
    next_id: "desk-2-2",
    extension: { ...extension, id: "desk-2" },
  };
  vi.mocked(sourcesClient.prepareExtension).mockResolvedValue({
    ...consent,
    extension: { ...extension, id: "desk-2" },
  });
  vi.mocked(sourcesClient.addExtension).mockResolvedValue({
    ...extension,
    id: "desk-2",
  });
  const { onOpen } = showTable([existing, colliding]);
  await pickFolder();
  fireEvent.click(
    within(await screen.findByRole("dialog")).getByRole("button", {
      name: "Add source",
    }),
  );
  await waitFor(() =>
    expect(onOpen).toHaveBeenCalledWith("source-provider:desk-2"),
  );
});
