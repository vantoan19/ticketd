// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render as renderWithDom,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { useState, type ReactNode } from "react";
import { TestReads } from "@/lib/workspace-reads/testing";
import { DocumentNavigation } from "@/features/documents/navigation";
import { invoke } from "@tauri-apps/api/core";
import { client } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import { workspaceClient } from "@/lib/api/workspace";
import { StatusLineRegion } from "@/components/ui/status-line";
import { ChatFeatureContext } from "@/features/chats/use-chats";
import { setNewTicketHandler } from "@/features/tickets/new-ticket-request";
import { Projects } from "./Projects";
import { SettingsNavigation } from "@/lib/settings-navigation";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/features/markdown/LazyMarkdownEditor", () => ({
  LazyMarkdownEditor: ({
    value,
    onChange,
    readOnly,
  }: {
    value: string;
    onChange: (value: string) => void;
    readOnly?: boolean;
  }) => (
    <textarea
      aria-label="Your thought"
      value={value}
      readOnly={readOnly}
      onChange={(event) => onChange(event.target.value)}
    />
  ),
}));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView = () => {};

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.mocked(invoke).mockReset();
});

const render = (children: ReactNode) =>
  renderWithDom(children, { wrapper: TestReads });

const project = {
  id: "p1",
  name: "Original",
  path: "/old",
  paths: ["/Users/me/src/old", "/other/checkout"],
};
const props = {
  projects: [project],
  loading: false,
  onChange: async () => {},
};

/** Opens a project row to its checkouts. */
function expand(name = "Original") {
  fireEvent.click(screen.getByRole("button", { name: new RegExp(`^${name}`) }));
}
/** Chooses an item from a project's "…" menu. */
async function chooseAction(item: string, name = "Original") {
  fireEvent.pointerDown(
    screen.getByRole("button", { name: `Actions for ${name}` }),
    { button: 0, ctrlKey: false },
  );
  const row = await screen.findByRole("menuitem", { name: item });
  const menu = row.closest('[role="menu"]') as HTMLElement;
  for (const entry of within(menu).getAllByRole("menuitem")) {
    expect(
      entry.firstElementChild?.tagName.toLowerCase(),
      entry.textContent,
    ).toBe("svg");
    expect(entry.firstElementChild?.getAttribute("aria-hidden")).toBe("true");
  }
  if (item === "Archive project") {
    expect(row.getAttribute("data-variant")).toBe("destructive");
  }
  fireEvent.click(row);
}

/** Hovers an element and returns the text of the tooltip it opens. */
async function hoverTooltip(element: HTMLElement) {
  fireEvent.pointerMove(element);
  const text = (await screen.findByRole("tooltip")).textContent;
  fireEvent.keyDown(document.body, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());
  return text;
}

test("shows checkouts home-relative on one line with the full path on hover", async () => {
  render(<Projects {...props} />);
  expand();
  const list = screen.getByRole("list", { name: "Checkouts of Original" });
  const [first, second] = Array.from(
    list.querySelectorAll<HTMLElement>('[data-slot="path-text"]'),
  );
  expect(first!.textContent).toBe("~/src/old");
  expect(second!.textContent).toBe("/other/checkout");
  // The full path is in a tooltip (P4), not a native title.
  expect(list.querySelector("[title]")).toBeNull();
  expect(await hoverTooltip(first!)).toBe("/Users/me/src/old");
  expect(await hoverTooltip(second!)).toBe("/other/checkout");
});

test("labels the project's own path as the first checkout, not the alphabetically first", () => {
  render(
    <Projects
      {...props}
      projects={[{ ...project, path: "/zeta", paths: ["/eta", "/zeta"] }]}
    />,
  );
  expand();
  const list = screen.getByRole("list", { name: "Checkouts of Original" });
  const [eta, zeta] = within(list).getAllByRole("listitem");
  expect(eta?.textContent).not.toContain("First checkout");
  expect(zeta?.textContent).toContain("First checkout");
});

test("shows the saved repository in the directory and in the expanded project", () => {
  const remote = "github.example/studio/receipt-verification";
  render(<Projects {...props} projects={[{ ...project, remote }]} />);
  expect(
    screen.getByRole("button", { name: new RegExp(`Original.*${remote}`) }),
  ).toBeTruthy();
  expand();
  // Once in the row, once in the open project for a narrow window.
  expect(screen.getAllByText(remote)).toHaveLength(2);
});

test("the New project hint does not promise dropping or name a macOS app", () => {
  render(<Projects {...props} projects={[]} />);
  fireEvent.click(screen.getByRole("button", { name: "New project" }));
  expect(screen.queryByText(/Finder|drop it/)).toBeNull();
});

test("copies a checkout path and the project ID, and shows the folder in the file manager", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    value: { writeText },
    configurable: true,
  });
  const reveal = vi.spyOn(workspaceClient, "reveal").mockResolvedValue();
  render(<Projects {...props} />);
  // The command-line hint is said once, above the list (plans PR-09).
  expect(screen.getByText(/checkout folder selects the project/)).toBeTruthy();
  await chooseAction("Copy project ID");
  await waitFor(() => expect(writeText).toHaveBeenCalledWith("p1"));
  expand();
  fireEvent.click(
    screen.getByRole("button", { name: "Copy path /other/checkout" }),
  );
  expect(writeText).toHaveBeenCalledWith("/other/checkout");
  const row = screen.getByText("/other/checkout").closest("li") as HTMLElement;
  fireEvent.click(
    within(row).getByRole("button", {
      name: /^Show in .*: \/other\/checkout$/,
    }),
  );
  expect(reveal).toHaveBeenCalledWith("/other/checkout");
});

test("Project instructions… in a row's menu opens Settings › Instructions on that Project", async () => {
  const openSettings = vi.fn();
  render(
    <SettingsNavigation.Provider value={openSettings}>
      <Projects {...props} />
    </SettingsNavigation.Provider>,
  );
  await chooseAction("Project instructions…");
  expect(openSettings).toHaveBeenCalledWith("instructions", {
    projectId: "p1",
  });
});

test("empty state explains and offers New project", () => {
  render(<Projects {...props} projects={[]} />);
  expect(screen.getByText(/No projects yet/)).toBeTruthy();
  expect(
    screen.getAllByText(/A project is a repository on this computer/),
  ).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "New project" }));
  expect(screen.getByRole("dialog", { name: "New project" })).toBeTruthy();
});

test("archives, undoes and reactivates from the Archived view", async () => {
  let saved = project as typeof project & { archived?: boolean };
  const update = vi
    .spyOn(client, "setProjectArchived")
    .mockImplementation(async (_id, archived) => {
      saved = { ...project, archived };
      return { project: saved, change: archived ? "archived" : "reactivated" };
    });
  function Page() {
    const [projects, setProjects] = useState([saved]);
    const [archived, setArchived] = useState(false);
    return (
      <Projects
        {...props}
        projects={projects}
        archived={archived}
        onArchivedChange={setArchived}
        onChange={async () => setProjects([saved])}
      />
    );
  }
  render(
    <StatusLineRegion>
      <Page />
    </StatusLineRegion>,
  );

  await chooseAction("Archive project");
  expect(await screen.findByText("No active projects")).toBeTruthy();
  const undo = screen.getByRole("button", { name: "Undo" });
  undo.focus();
  fireEvent.click(undo);
  expect(update).toHaveBeenLastCalledWith(project.id, false, "archived");
  const actions = await screen.findByRole("button", {
    name: "Actions for Original",
  });
  expect(document.activeElement).toBe(actions);
  vi.spyOn(Date, "now").mockReturnValue(Date.now() + 401);
  await chooseAction("Archive project");
  await screen.findByText("No active projects");
  fireEvent.click(screen.getByText("Archived", { exact: true }));
  expand();
  expect(screen.queryByRole("button", { name: "Remove checkout" })).toBeNull();
  expect(
    screen.getByRole("button", { name: "Copy path /other/checkout" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Reactivate Original" }));
  expect(await screen.findByText("No archived projects")).toBeTruthy();
  expect(screen.getByText("Reactivated Original")).toBeTruthy();
});

test("archiving a Project keeps its expanded controls disabled while saving", async () => {
  let finish!: (value: typeof project & { archived: boolean }) => void;
  vi.spyOn(client, "setProjectArchived").mockImplementation(
    () =>
      new Promise((resolve) => {
        finish = (saved) => resolve({ project: saved, change: "archived" });
      }),
  );
  render(<Projects {...props} onOpenTickets={vi.fn()} />);
  expand();
  await chooseAction("Archive project");
  expect(await screen.findByText("Archiving…")).toBeTruthy();
  for (const name of [
    /^Original/,
    "Open tickets of Original",
    "Actions for Original",
    "Copy path /other/checkout",
    "Remove checkout",
    /^Show in /,
  ]) {
    const buttons = screen.getAllByRole("button", { name });
    for (const button of buttons)
      expect(button).toHaveProperty("disabled", true);
  }
  await act(async () => finish({ ...project, archived: true }));
});

test.each(["Edit project", "Register checkout"])(
  "an external archive closes %s and reactivation leaves it closed",
  async (name) => {
    const { rerender } = render(<Projects {...props} />);
    await chooseAction(String(name) + "…");
    await screen.findByRole("dialog", { name });
    rerender(
      <Projects {...props} projects={[{ ...project, archived: true }]} />,
    );
    await waitFor(() =>
      expect(screen.queryByRole("dialog", { name })).toBeNull(),
    );
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole("heading", { name: "Projects" }),
      ),
    );
    rerender(<Projects {...props} />);
    await screen.findByRole("button", { name: "Actions for Original" });
    expect(screen.queryByRole("dialog", { name })).toBeNull();
  },
);

test.each([false, true])(
  "an external archive restores focus with neighbor archived = %s",
  (archiveNeighbor) => {
    const other = { ...project, id: "p2", name: "Another" };
    const last = { ...project, id: "p3", name: "Third" };
    const { rerender } = render(
      <Projects {...props} projects={[project, other, last]} />,
    );
    screen.getByRole("button", { name: /^Original/ }).focus();
    rerender(
      <Projects
        {...props}
        projects={[
          { ...project, archived: true },
          { ...other, archived: archiveNeighbor },
          last,
        ]}
      />,
    );
    const target = archiveNeighbor
      ? screen.getByRole("heading", { name: "Projects" })
      : screen.getByRole("button", { name: "Actions for Another" });
    expect(document.activeElement).toBe(target);
  },
);

test("an edit failure after external archive stays out of the next Project dialog", async () => {
  const other = { ...project, id: "p2", name: "Another" };
  let reject!: (reason: Error) => void;
  const edit = vi.spyOn(client, "editProject").mockImplementation(
    () =>
      new Promise((_, fail) => {
        reject = fail;
      }),
  );
  const { rerender } = render(
    <Projects {...props} projects={[project, other]} />,
  );
  await chooseAction("Edit project…");
  const dialog = () => screen.getByRole("dialog", { name: "Edit project" });
  fireEvent.change(within(dialog()).getByLabelText("Project name"), {
    target: { value: "Draft rename" },
  });
  const save = within(dialog()).getByRole("button", { name: "Save project" });
  await waitFor(() => expect(save).toHaveProperty("disabled", false));
  fireEvent.click(save);
  expect(edit).toHaveBeenCalledWith(project.id, "Draft rename", project.path);

  rerender(
    <Projects {...props} projects={[{ ...project, archived: true }, other]} />,
  );
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await chooseAction("Edit project…", "Another");
  await act(async () => reject(new Error("Stale save failure")));
  expect(within(dialog()).queryByRole("alert")).toBeNull();
  expect(within(dialog()).getByLabelText("Project name")).toHaveProperty(
    "value",
    "Another",
  );
  await waitFor(() =>
    expect(
      within(dialog()).getByRole("button", { name: "Save project" }),
    ).toHaveProperty("disabled", false),
  );
});

test("a new project waits for a folder, fills its name from it, then saves", async () => {
  const chooseFolder = vi
    .spyOn(workspaceClient, "chooseFolder")
    .mockResolvedValue("/Users/me/src/mobile-app");
  const create = vi.spyOn(client, "createProject").mockResolvedValue(project);
  const onChange = vi.fn().mockResolvedValue(undefined);
  render(<Projects {...props} onChange={onChange} />);
  fireEvent.click(screen.getByRole("button", { name: "New project" }));
  const dialog = screen.getByRole("dialog", { name: "New project" });
  const create_ = within(dialog).getByRole("button", {
    name: "Create project",
  });
  expect(create_).toHaveProperty("disabled", true);
  expect(within(dialog).getByText("Folder")).toBeTruthy();
  expect(within(dialog).getByText("No folder chosen")).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "Choose…" }));
  expect(chooseFolder).toHaveBeenCalledWith({ title: "Choose the folder" });
  await waitFor(() =>
    expect(
      within(dialog).getByRole("button", { name: "Change…" }),
    ).toBeTruthy(),
  );
  expect(within(dialog).getByRole("textbox", { name: "Name" })).toHaveProperty(
    "value",
    "Mobile App",
  );
  await waitFor(() => expect(create_).toHaveProperty("disabled", false));
  fireEvent.click(create_);
  await waitFor(() =>
    expect(create).toHaveBeenCalledWith(
      "Mobile App",
      "/Users/me/src/mobile-app",
    ),
  );
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(onChange).toHaveBeenCalled();
});

test("a new project can save the remote detected from its folder", async () => {
  vi.spyOn(workspaceClient, "chooseFolder").mockResolvedValue("/work/checkout");
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "detect_project_remote")
      return { suggested: "github.com/team/app", candidates: [] };
    if (command === "create_project")
      return { ...project, remote: "github.com/team/app" };
    return null;
  });
  render(<Projects {...props} />);
  fireEvent.click(screen.getByRole("button", { name: "New project" }));
  const dialog = within(screen.getByRole("dialog", { name: "New project" }));
  fireEvent.click(dialog.getByRole("button", { name: "Choose…" }));
  const remote = await dialog.findByRole("textbox", { name: "Project remote" });
  await waitFor(() =>
    expect(remote).toHaveProperty("value", "github.com/team/app"),
  );
  fireEvent.click(dialog.getByRole("button", { name: "Create project" }));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("create_project", {
      name: "Checkout",
      path: "/work/checkout",
      remote: "github.com/team/app",
    }),
  );
});

test.each(["reopening the dialog", "returning to a folder"])(
  "a new project waits for a fresh checkout suggestion after %s",
  async (action) => {
    const checkout = "/work/checkout";
    const chooseFolder = vi
      .spyOn(workspaceClient, "chooseFolder")
      .mockResolvedValue(checkout);
    let finish!: (value: unknown) => void;
    const refreshed = new Promise((resolve) => {
      finish = resolve;
    });
    let checked = false;
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === "detect_project_remote") {
        if (!args || !("path" in args) || args.path !== checkout)
          return new Promise(() => {});
        if (checked) return refreshed;
        checked = true;
        return { suggested: "github.com/team/old", candidates: [] };
      }
      return null;
    });
    render(<Projects {...props} />);
    const open = () =>
      fireEvent.click(screen.getByRole("button", { name: "New project" }));
    const name = () => screen.getByRole("textbox", { name: "Name" });
    const remote = () =>
      screen.getByRole("textbox", { name: "Project remote" });
    open();
    fireEvent.click(screen.getByRole("button", { name: "Choose…" }));
    await waitFor(() =>
      expect(remote()).toHaveProperty("value", "github.com/team/old"),
    );

    if (action === "reopening the dialog") {
      fireEvent.change(name(), { target: { value: "Draft name" } });
      fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
      await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
      open();
      expect(name()).toHaveProperty("value", "Draft name");
    } else {
      chooseFolder.mockResolvedValueOnce("/work/other");
      const changeFolder = screen.getByRole("button", { name: "Change…" });
      fireEvent.click(changeFolder);
      await waitFor(() => expect(name()).toHaveProperty("value", "Other"));
      fireEvent.click(changeFolder);
      await waitFor(() => expect(name()).toHaveProperty("value", "Checkout"));
    }

    const create = screen.getByRole("button", { name: "Create project" });
    expect(create).toHaveProperty("disabled", true);
    expect(remote()).toHaveProperty("value", "");
    await act(async () =>
      finish({ suggested: "github.com/team/current", candidates: [] }),
    );
    expect(create).toHaveProperty("disabled", false);
    expect(remote()).toHaveProperty("value", "github.com/team/current");
  },
);

test("a late checkout suggestion preserves the typed remote", async () => {
  let finish!: (value: unknown) => void;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "detect_project_remote")
      return new Promise((resolve) => {
        finish = resolve;
      });
    return null;
  });
  vi.spyOn(workspaceClient, "chooseFolder").mockResolvedValue("/work/checkout");
  render(<Projects {...props} />);
  fireEvent.click(screen.getByRole("button", { name: "New project" }));
  fireEvent.click(screen.getByRole("button", { name: "Choose…" }));
  await screen.findByRole("button", { name: "Change…" });
  const field = screen.getByRole("textbox", { name: "Project remote" });
  fireEvent.change(field, { target: { value: "github.com/me/fork" } });
  expect(screen.getByRole("button", { name: "Create project" })).toHaveProperty(
    "disabled",
    false,
  );
  await act(async () =>
    finish({ suggested: "github.com/team/app", candidates: [] }),
  );
  expect(field).toHaveProperty("value", "github.com/me/fork");
});

test("a checkout remote mismatch warns without replacing the saved remote or blocking Save", async () => {
  const saved = { ...project, remote: "github.com/team/app" };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "detect_project_remote")
      return {
        suggested: "github.com/team/fork",
        candidates: [{ name: "mirror", remote: "github.com/team/mirror" }],
      };
    if (command === "edit_project") return saved;
    return null;
  });
  render(<Projects {...props} projects={[saved]} />);
  await chooseAction("Edit project…");
  const dialog = within(screen.getByRole("dialog", { name: "Edit project" }));
  const warning = await dialog.findByRole("status");
  expect(warning.textContent).toMatch(/checkout remotes differ/i);
  expect(warning.textContent).toContain("github.com/team/fork");
  expect(
    dialog.getByRole("combobox", { name: "Checkout remotes" }),
  ).toBeTruthy();
  expect(
    dialog.getByRole("textbox", {
      name: "Project remote",
      description: /checkout remotes differ/i,
    }),
  ).toHaveProperty("value", saved.remote);
  const save = dialog.getByRole("button", { name: "Save project" });
  expect(save).toHaveProperty("disabled", false);
  fireEvent.click(save);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(invoke).toHaveBeenCalledWith("edit_project", {
    id: saved.id,
    name: saved.name,
    path: saved.path,
  });
});

test("only correcting the remote clears its refusal and the checkout hint stays", async () => {
  const saved = { ...project, remote: "github.com/team/app" };
  const refusal = "Project remote github.com/team/archive belongs to Archive.";
  const hint = "Checkout remotes differ from the saved Project remote.";
  const suggestion = "The checkout suggests github.com/team/fork.";
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "detect_project_remote")
      return { suggested: "github.com/team/fork", candidates: [] };
    if (command === "edit_project")
      throw { code: "project_remote_taken", message: refusal };
    return null;
  });
  render(<Projects {...props} projects={[saved]} />);
  await chooseAction("Edit project…");
  const dialog = within(screen.getByRole("dialog", { name: "Edit project" }));
  const remote = dialog.getByRole("textbox", { name: "Project remote" });
  const name = dialog.getByRole("textbox", {
    name: "Project name",
    description: "",
  });
  fireEvent.change(remote, { target: { value: "github.com/team/archive" } });
  fireEvent.click(dialog.getByRole("button", { name: "Save project" }));
  await dialog.findByText(refusal);
  expect(remote).toHaveProperty("value", "github.com/team/archive");
  name.focus();
  fireEvent.change(name, { target: { value: "Renamed" } });
  remote.focus();
  expect(document.activeElement).toBe(
    dialog.getByRole("textbox", {
      name: "Project remote",
      description: `${refusal} ${hint} ${suggestion}`,
    }),
  );
  expect(remote.getAttribute("aria-invalid")).toBe("true");
  fireEvent.change(remote, { target: { value: "github.com/team/app" } });
  expect(
    dialog.getByRole("textbox", {
      name: "Project remote",
      description: `${hint} ${suggestion}`,
    }),
  ).toBe(remote);
  expect(remote.getAttribute("aria-invalid")).toBeNull();
  expect(dialog.queryByText(refusal)).toBeNull();
  fireEvent.click(dialog.getByRole("button", { name: "Cancel" }));
  expect(
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "edit_project"),
  ).toHaveLength(1);
});

test("the project remote can be changed to a checkout candidate or cleared after an inline refusal", async () => {
  const saved = { ...project, remote: "github.com/team/app" };
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "detect_project_remote")
      return {
        suggested: null,
        candidates: [
          { name: "archive", remote: "github.com/team/archive" },
          { name: "mirror", remote: "github.com/team/mirror" },
          { name: "team", remote: "github.com/TEAM/App" },
        ],
      };
    if (command === "edit_project") {
      if (args && "clearRemote" in args) return { ...saved, remote: null };
      throw {
        code: "project_remote_taken",
        message: "Project remote github.com/team/archive belongs to Archive.",
      };
    }
    return null;
  });
  render(<Projects {...props} projects={[saved]} />);
  await chooseAction("Edit project…");
  const field = await screen.findByRole("textbox", { name: "Project remote" });
  expect(field).toHaveProperty("value", saved.remote);
  const candidates = await screen.findByRole("combobox", {
    name: "Checkout remotes",
  });
  expect(screen.queryByText(/checkout remotes differ/i)).toBeNull();
  fireEvent.keyDown(candidates, { key: "Enter" });
  fireEvent.click(await screen.findByRole("option", { name: /archive/ }));
  expect(field).toHaveProperty("value", "github.com/team/archive");
  fireEvent.click(screen.getByRole("button", { name: "Save project" }));
  await screen.findByText(/belongs to Archive/);
  expect(field.getAttribute("aria-invalid")).toBe("true");
  fireEvent.change(field, { target: { value: "" } });
  fireEvent.click(screen.getByRole("button", { name: "Save project" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(invoke).toHaveBeenCalledWith("edit_project", {
    id: saved.id,
    name: saved.name,
    path: saved.path,
    clearRemote: true,
  });
});

test("cancelling the folder picker keeps Create project disabled", async () => {
  const choose = vi
    .spyOn(workspaceClient, "chooseFolder")
    .mockResolvedValue(null);
  render(<Projects {...props} />);
  fireEvent.click(screen.getByRole("button", { name: "New project" }));
  fireEvent.click(screen.getByRole("button", { name: "Choose…" }));
  await waitFor(() => expect(choose).toHaveBeenCalled());
  expect(screen.getByRole("button", { name: "Create project" })).toHaveProperty(
    "disabled",
    true,
  );
});

test("renames a project from its menu and shows a save failure in the dialog", async () => {
  vi.spyOn(client, "editProject").mockRejectedValue({
    code: "workspace_read_only",
    message: "workspace database error: attempt to write a readonly database",
  });
  render(<Projects {...props} />);
  await chooseAction("Edit project…");
  const dialog = await screen.findByRole("dialog", { name: "Edit project" });
  fireEvent.click(within(dialog).getByRole("button", { name: "Save project" }));
  const alert = await within(dialog).findByRole("alert");
  expect(alert.textContent).toContain(
    "Couldn't save the project. The workspace is read-only, so nothing changed.",
  );
  // The raw text stays under Details, and the valid name is not marked invalid (PR-05).
  expect(alert.textContent).not.toContain("readonly database");
  expect(
    within(dialog).getByLabelText("Project name").getAttribute("aria-invalid"),
  ).toBeNull();
});

test("registers a checkout by choosing a folder", async () => {
  vi.spyOn(workspaceClient, "chooseFolder").mockResolvedValue("/work/tree");
  const register = vi
    .spyOn(client, "registerCheckout")
    .mockResolvedValue(project);
  render(<Projects {...props} />);
  await chooseAction("Register checkout…");
  const dialog = await screen.findByRole("dialog", {
    name: "Register checkout",
  });
  const submit = within(dialog).getByRole("button", {
    name: "Register checkout",
  });
  expect(submit).toHaveProperty("disabled", true);
  fireEvent.click(within(dialog).getByRole("button", { name: "Choose…" }));
  await waitFor(() => expect(submit).toHaveProperty("disabled", false));
  fireEvent.click(submit);
  await waitFor(() =>
    expect(register).toHaveBeenCalledWith("p1", "/work/tree"),
  );
});

test("a completed registration cannot close a different checkout dialog", async () => {
  const other = { ...project, id: "p2", name: "Another" };
  vi.spyOn(workspaceClient, "chooseFolder").mockResolvedValue("/work/tree");
  let finish!: (saved: typeof project) => void;
  const register = vi.spyOn(client, "registerCheckout").mockImplementation(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  const { rerender } = render(
    <Projects {...props} projects={[project, other]} />,
  );
  await chooseAction("Register checkout…");
  const dialog = () =>
    screen.getByRole("dialog", { name: "Register checkout" });
  fireEvent.click(within(dialog()).getByRole("button", { name: "Choose…" }));
  const submit = within(dialog()).getByRole("button", {
    name: "Register checkout",
  });
  await waitFor(() => expect(submit).toHaveProperty("disabled", false));
  fireEvent.click(submit);
  expect(register).toHaveBeenCalledWith("p1", "/work/tree");

  rerender(
    <Projects {...props} projects={[{ ...project, archived: true }, other]} />,
  );
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await chooseAction("Register checkout…", "Another");
  expect(dialog().textContent).toContain("Another");
  await act(async () => finish(project));
  expect(dialog().textContent).toContain("Another");
});

test("removing a checkout acts at once and Undo registers it again", async () => {
  // Plans PR-01: no inline confirmation pushing the page down.
  const remove = vi.spyOn(client, "removeCheckout").mockResolvedValue(project);
  const register = vi
    .spyOn(client, "registerCheckout")
    .mockResolvedValue(project);
  render(
    <StatusLineRegion>
      <Projects {...props} />
    </StatusLineRegion>,
  );
  expand();
  const row = screen.getByText("/other/checkout").closest("li") as HTMLElement;
  fireEvent.click(within(row).getByRole("button", { name: "Remove checkout" }));
  await waitFor(() =>
    expect(remove).toHaveBeenCalledWith("p1", "/other/checkout"),
  );
  expect(await screen.findByText("Removed checkout checkout")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() =>
    expect(register).toHaveBeenCalledWith("p1", "/other/checkout"),
  );
});

test("lists a project's menu rows in the approved groups", async () => {
  render(<Projects {...props} />);
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Actions for Original" }),
    { button: 0, ctrlKey: false },
  );
  const menu = (await screen.findByRole("menu")) as HTMLElement;
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual([
    expect.stringMatching(/^Show in /),
    "New ticket",
    "New Chat",
    "Edit project…",
    "Register checkout…",
    "Copy project ID",
    "Archive project",
  ]);
  expect(within(menu).getAllByRole("separator")).toHaveLength(3);
});

test("New ticket opens New ticket in this project", async () => {
  const handler = vi.fn();
  setNewTicketHandler(handler);
  try {
    render(<Projects {...props} />);
    await chooseAction("New ticket");
    expect(handler).toHaveBeenCalledWith({ body: "", project: "p1" });
  } finally {
    setNewTicketHandler(null);
  }
});

test("New Chat starts a Chat linked to this project in its checkout", async () => {
  const requestChat = vi.fn();
  render(
    <ChatFeatureContext
      value={
        {
          overview: {},
          revision: 0,
          openRequest: null,
          chatRequest: null,
          requestChat,
        } as never
      }
    >
      <Projects {...props} />
    </ChatFeatureContext>,
  );
  await chooseAction("New Chat");
  expect(requestChat).toHaveBeenCalledWith({
    kind: "new",
    start: {
      project: { kind: "project", id: "p1", title: "Original" },
      folder: "/old",
    },
  });
});

test("opens the tickets of a project from its row", () => {
  const onOpenTickets = vi.fn();
  render(<Projects {...props} onOpenTickets={onOpenTickets} />);
  fireEvent.click(
    screen.getByRole("button", { name: "Open tickets of Original" }),
  );
  expect(onOpenTickets).toHaveBeenCalledWith(project);
});

test("says how many tickets have no project and shows them", async () => {
  vi.spyOn(client, "countTickets").mockImplementation(
    async (filter) =>
      ({
        total: filter.unlinked ? 4 : 1,
        done: 0,
        canceled: 0,
        duplicate: 0,
      }) as Awaited<ReturnType<typeof client.countTickets>>,
  );
  const onShowUnassigned = vi.fn();
  render(<Projects {...props} onShowUnassigned={onShowUnassigned} />);
  expect(await screen.findByText(/4 tickets have no project/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Show them" }));
  expect(onShowUnassigned).toHaveBeenCalled();
});

test("a long checkout path keeps all its text for the middle to truncate", () => {
  const long =
    "/private/tmp/claude-501/-Users-me-Projects/8b654d0c-8f7d/repo-api";
  render(<Projects {...props} projects={[{ ...project, paths: [long] }]} />);
  expand();
  const path = document.querySelector('[data-slot="path-text"]');
  expect(path?.textContent).toBe(long);
});

test("arranges its own entrance: the header, then each project, a stagger step apart", () => {
  const { container } = render(
    <Projects
      {...props}
      projects={[project, { ...project, id: "p2", name: "Second" }]}
    />,
  );
  expect(
    container
      .querySelector('[data-slot="management-page"]')
      ?.hasAttribute("data-own-entrance"),
  ).toBe(true);
  const steps = [...container.querySelectorAll<HTMLElement>("[data-enter]")];
  expect(
    steps.map((step) => step.style.getPropertyValue("--enter-step")),
  ).toEqual(["0", "1", "2"]);
  expect(steps[0]?.querySelector("h1")?.textContent).toBe("Projects");
  expect(steps.slice(1).map((step) => step.textContent)).toEqual([
    expect.stringContaining("Original"),
    expect.stringContaining("Second"),
  ]);
});

test("archived Project instructions remain inspectable in the expanded row", async () => {
  const openDocument = vi.fn();
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "project_instructions")
      return {
        project_id: project.id,
        project_name: project.name,
        archived: true,
        guide_mode: "none",
        guide_id: null,
        trashed_guide: null,
        effective_guide: null,
        topics: [
          {
            topic: "files",
            document: {
              id: "project-files",
              heading: "Instructions for files",
            },
            instruction_mode: "append",
            trashed: true,
            first_line: "Keep originals",
            workspace_has_instructions: false,
          },
          {
            topic: "tickets",
            document: {
              id: "project-tickets",
              heading: "Instructions for tickets",
            },
            instruction_mode: "replace",
            trashed: false,
            first_line: "Show the migration checklist",
            workspace_has_instructions: true,
          },
        ],
      };
    return [];
  });
  render(
    <DocumentNavigation value={openDocument}>
      <Projects
        {...props}
        projects={[{ ...project, archived: true }]}
        archived
      />
    </DocumentNavigation>,
  );
  expand();
  await screen.findByText("Show the migration checklist");
  expect(screen.getByText("Replaces Workspace")).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Change Agent guide" }),
  ).toBeNull();
  expect(
    screen.getByRole("button", { name: "Reactivate Original" }),
  ).toBeTruthy();
  fireEvent.click(
    screen.getByRole("button", { name: "Open instructions for tickets" }),
  );
  expect(openDocument).toHaveBeenCalledWith("project-tickets");
  expect(screen.getByText("In Trash")).toBeTruthy();
  expect(screen.getByText("Adds to Workspace when restored")).toBeTruthy();
  fireEvent.click(
    screen.getByRole("button", { name: "Open instructions for files" }),
  );
  expect(openDocument).toHaveBeenCalledWith("project-files");
});

test("a Project topic draft stays open when its row leaves the Active list", async () => {
  const document = {
    id: "project-tickets",
    title: "Instructions for tickets",
    heading: "Instructions for tickets",
    project_id: project.id,
    role: { kind: "instructions", topic: "tickets" },
    instruction_mode: "append",
    body: "Original text",
    created_at: "2020-01-02T15:00:00Z",
    updated_at: "2020-01-02T15:00:00Z",
    trashed: false,
  };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "show_document") return document;
    if (command === "workspace_instructions")
      return {
        guides: [],
        active_guide_id: null,
        trashed_guide: null,
        topics: [],
      };
    if (command === "project_instructions")
      return {
        project_id: project.id,
        project_name: project.name,
        archived: false,
        guide_mode: "inherit",
        guide_id: null,
        trashed_guide: null,
        effective_guide: null,
        topics: [
          {
            topic: "tickets",
            document,
            instruction_mode: "append",
            trashed: false,
            first_line: document.body,
            workspace_has_instructions: false,
          },
        ],
      };
    return [];
  });
  const { rerender } = render(<Projects {...props} />);
  expand();
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Edit instructions for tickets",
    }),
  );
  const editor = await screen.findByRole("textbox", { name: "Your thought" });
  fireEvent.change(editor, { target: { value: "Keep my unsaved draft" } });
  const archivedProject = { ...project, archived: true };
  rerender(<Projects {...props} projects={[archivedProject]} />);
  await screen.findByText(
    "Original is archived. Reactivate this Project to edit its instructions.",
  );
  expect(screen.getByRole("textbox", { name: "Your thought" })).toBe(editor);
  expect(editor).toHaveProperty("value", "Keep my unsaved draft");
  expect(editor).toHaveProperty("readOnly", true);

  rerender(<Projects {...props} projects={[archivedProject]} archived />);
  expect(screen.getByRole("textbox", { name: "Your thought" })).toBe(editor);
  expect(editor).toHaveProperty("value", "Keep my unsaved draft");
});

test("shows project placeholders while loading and never No projects yet while loading or after failure", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const retry = vi.fn(async () => {});
    const failure = describeFailure(
      new Error("database is busy"),
      "load Projects",
    );
    const { rerender } = render(
      <Projects
        {...props}
        projects={[]}
        loading
        known={false}
        failure={null}
        retry={retry}
      />,
    );

    // The shared rows hold themselves back 300ms in CSS.
    expect(screen.getByRole("status").textContent).toContain(
      "Loading projects",
    );
    expect(screen.queryByText("No projects yet")).toBeNull();

    rerender(
      <Projects
        {...props}
        projects={[]}
        loading={false}
        known={false}
        failure={failure}
        retry={retry}
      />,
    );
    expect(screen.queryByText("No projects yet")).toBeNull();
    expect(screen.getByRole("alert").textContent).toContain(
      "Couldn't load Projects",
    );
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(retry).toHaveBeenCalledOnce();

    // A settled empty read renders No projects yet.
    rerender(
      <Projects
        {...props}
        projects={[]}
        loading={false}
        known
        failure={null}
        retry={retry}
      />,
    );
    expect(screen.getByText("No projects yet")).toBeTruthy();

    // A failed refresh over known rows keeps them and shows compact Retry.
    rerender(
      <Projects
        {...props}
        projects={[project]}
        loading={false}
        known
        failure={failure}
        retry={retry}
      />,
    );
    expect(screen.getByText("Original")).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toContain(
      "Couldn't load Projects",
    );
  } finally {
    vi.useRealTimers();
  }
});

test("shows eight checkouts, then the rest on request", () => {
  const paths = Array.from({ length: 11 }, (_, n) => `/src/tree-${n}`);
  render(<Projects {...props} projects={[{ ...project, paths }]} />);
  expand();
  const list = screen.getByRole("list", { name: "Checkouts of Original" });
  const shown = () => list.querySelectorAll('[data-slot="path-text"]').length;
  expect(shown()).toBe(8);

  fireEvent.click(within(list).getByRole("button", { name: "Show 3 more" }));
  expect(shown()).toBe(11);
  fireEvent.click(within(list).getByRole("button", { name: "Show fewer" }));
  expect(shown()).toBe(8);
});
