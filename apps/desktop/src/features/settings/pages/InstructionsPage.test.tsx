// @vitest-environment jsdom
import { invoke, type InvokeArgs } from "@tauri-apps/api/core";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { DocumentNavigation } from "@/features/documents/navigation";
import {
  fakeChangeSignal,
  type FakeChangeSignal,
} from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { SettingsView } from "../SettingsView";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/features/markdown/LazyMarkdownEditor", () => ({
  LazyMarkdownEditor: ({
    value,
    onChange,
    placeholder,
    readOnly,
  }: {
    value: string;
    onChange: (value: string) => void;
    placeholder?: string;
    readOnly?: boolean;
  }) => (
    <textarea
      aria-label="Your thought"
      placeholder={placeholder}
      readOnly={readOnly}
      value={value}
      onChange={(event) => onChange(event.target.value)}
    />
  ),
}));

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const updatedAt = "2020-01-03T15:00:00Z";
const outline =
  "## Ticket types\n\n## Tags\n\n- Tags in this Workspace: `area:web`.\n\n## Workflows by type\n\n## Reporting to ticketd";
const newGuide = {
  id: "guide-id",
  title: "Untitled guide",
  heading: "Untitled guide",
  body: outline,
  created_at: "2020-01-02T15:00:00Z",
  updated_at: "2020-01-02T15:00:00Z",
  trashed: false,
  role: { kind: "workflow_guide" },
};

const everydayGuide = {
  ...newGuide,
  id: "everyday-guide-id",
  title: "Everyday workflow",
  heading: "Everyday workflow",
};
const revisedGuide = {
  ...newGuide,
  id: "revised-id",
  title: "Revised workflow",
  heading: "Revised workflow",
};

function renderInstructions(
  initialGuides: (typeof newGuide)[] = [],
  initialActiveId: string | null = null,
  openDocument = vi.fn(),
  setupProject?: (command: string, args: InvokeArgs | undefined) => unknown,
  signal?: FakeChangeSignal,
) {
  const guides = [...initialGuides];
  let activeGuideId = initialActiveId;
  let trashedGuideId: string | null = null;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const project = setupProject?.(command, args);
    if (project !== undefined) return project;
    const id = args && "id" in args ? args.id : undefined;
    const guide = guides.find((item) => item.id === id);
    switch (command) {
      case "workspace_instructions":
        return {
          active_guide_id: activeGuideId,
          guides: guides.filter((item) => !item.trashed),
          trashed_guide:
            guides.find((item) => item.id === trashedGuideId) ?? null,
          topics: [],
        };
      case "create_workflow_guide":
        if (guides.length === 0) activeGuideId = newGuide.id;
        guides.push(newGuide);
        return newGuide;
      case "stop_workflow_guide":
        if (activeGuideId === id) activeGuideId = null;
        return null;
      case "choose_workflow_guide":
        if (id !== null && !guide) throw new Error("Expected a guide choice");
        activeGuideId = guide?.id ?? null;
        return null;
      case "trash_workflow_guide": {
        if (!guide) throw new Error("Expected a guide to trash");
        const wasActive = activeGuideId === guide.id;
        if (wasActive) {
          activeGuideId = null;
          trashedGuideId = guide.id;
        }
        guides[guides.indexOf(guide)] = { ...guide, trashed: true };
        return {
          was_active: wasActive,
          project_ids: wasActive ? ["project-a", "project-b"] : [],
        };
      }
      case "undo_trash_workflow_guide":
      case "set_document_trashed": {
        if (!guide || !args) throw new Error("Expected a guide to restore");
        const restored = { ...guide, trashed: false };
        guides[guides.indexOf(guide)] = restored;
        if (trashedGuideId === guide.id) trashedGuideId = null;
        if ("wasActive" in args && args.wasActive) activeGuideId = guide.id;
        return restored;
      }
      case "duplicate_workflow_guide": {
        if (!guide) throw new Error("Expected a source guide");
        const copy = {
          ...guide,
          id: "copy-id",
          title: guide.title + " copy",
          heading: guide.heading + " copy",
        };
        guides.push(copy);
        return copy;
      }
      case "save_document": {
        if (!guide || !args || !("title" in args) || !("body" in args))
          throw new Error("Expected the guide title and body");
        const saved = {
          ...guide,
          title: String(args.title),
          heading: String(args.title),
          body: String(args.body),
          updated_at: updatedAt,
        };
        guides[guides.indexOf(guide)] = saved;
        return saved;
      }
      case "show_document":
        return guide;
      case "document_version":
        return [guide?.updated_at, false];
      default:
        return [];
    }
  });
  return render(
    <TestReads {...(signal && { signal })}>
      <DocumentNavigation value={openDocument}>
        <StatusLineRegion>
          <SettingsView selected="instructions" onRestore={async () => {}} />
        </StatusLineRegion>
      </DocumentNavigation>
    </TestReads>,
  );
}

test("writes the first guide from the Workspace outline and reopens the saved edits", async () => {
  renderInstructions();
  expect(
    screen.getByRole("heading", { level: 1, name: "Instructions" }),
  ).toBeTruthy();
  await screen.findByText("No workflow guide yet");
  expect(screen.queryByRole("button", { name: "New guide" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Write a guide" }));

  const editor = await screen.findByRole("dialog", { name: "Workflow guide" });
  expect(invoke).toHaveBeenCalledWith("create_workflow_guide", {
    requestId: expect.any(String),
  });
  const title = within(editor).getByRole("textbox", { name: "Title" });
  const body = within(editor).getByRole("textbox", { name: "Your thought" });
  expect(title).toHaveProperty("value", "Untitled guide");
  expect(body).toHaveProperty("value", outline);
  await within(editor).findByText("Active workflow guide");
  expect(within(editor).getByText("Kept in Documents")).toBeTruthy();
  expect(
    within(editor).getByText("Start writing. We’ll save as you go."),
  ).toBeTruthy();

  fireEvent.change(title, { target: { value: "Everyday workflow" } });
  fireEvent.change(body, { target: { value: "Use one Type tag." } });
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith(
      "save_document",
      expect.objectContaining({
        id: "guide-id",
        title: "Everyday workflow",
        body: "Use one Type tag.",
        expectedUpdatedAt: newGuide.updated_at,
      }),
    ),
  );
  fireEvent.keyDown(title, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  await screen.findByText("Everyday workflow");
  expect(screen.getByRole("button", { name: "New guide" })).toBeTruthy();
  expect(screen.getByText("Updated").textContent).toMatch(/^Updated .*2020$/);

  const open = screen.getByRole("button", { name: "Open" });
  await waitFor(() => expect(document.activeElement).toBe(open));
  fireEvent.click(open);
  const reopened = await screen.findByRole("dialog", {
    name: "Workflow guide",
  });
  expect(
    within(reopened).getByRole("textbox", { name: "Title" }),
  ).toHaveProperty("value", "Everyday workflow");
  expect(
    within(reopened).getByRole("textbox", { name: "Your thought" }),
  ).toHaveProperty("value", "Use one Type tag.");
  fireEvent.click(within(reopened).getByRole("button", { name: "Close" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  fireEvent.click(open);
  await screen.findByRole("dialog", { name: "Workflow guide" });
  // Press outside the portaled dialog, on the blurred Settings page.
  const outside = screen.getByText(
    "Tell agents how you work in this Workspace.",
  );
  fireEvent.pointerDown(outside, { button: 0 });
  fireEvent.click(outside);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

test("chooses among saved guides or stops using a guide", async () => {
  renderInstructions([everydayGuide, revisedGuide], everydayGuide.id);
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "Change" }));
  let menu = screen.getByRole("menu");
  expect(
    within(menu)
      .getAllByRole("menuitemradio")
      .map((row) => row.textContent),
  ).toEqual(["Everyday workflow", "Revised workflow", "No guide"]);
  expect(
    within(menu).getByRole("menuitemradio", { checked: true }).textContent,
  ).toBe("Everyday workflow");

  await user.click(
    within(menu).getByRole("menuitemradio", { name: "Revised workflow" }),
  );
  await screen.findByText("Revised workflow");
  expect(invoke).toHaveBeenCalledWith("choose_workflow_guide", {
    id: revisedGuide.id,
    requestId: expect.any(String),
  });

  await user.click(screen.getByRole("button", { name: "Change" }));
  menu = screen.getByRole("menu");
  expect(
    within(menu).getByRole("menuitemradio", { checked: true }).textContent,
  ).toBe("Revised workflow");
  await user.click(
    within(menu).getByRole("menuitemradio", { name: "No guide" }),
  );
  await screen.findByText("Agents follow your requests and their usual rules.");
  expect(screen.queryByRole("button", { name: "Open" })).toBeNull();

  await user.click(screen.getByRole("button", { name: "Choose" }));
  menu = screen.getByRole("menu");
  expect(
    within(menu).getByRole("menuitemradio", { checked: true }).textContent,
  ).toBe("No guide");
});

test("changes the guide in use from the editor metadata and actions menu", async () => {
  renderInstructions([everydayGuide], everydayGuide.id);
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "New guide" }));
  const editor = await screen.findByRole("dialog", { name: "Workflow guide" });
  await user.click(
    within(editor).getByRole("button", { name: "Use this guide" }),
  );
  await within(editor).findByText("Active workflow guide");

  const actions = within(editor).getByRole("button", {
    name: "Workflow guide actions",
  });
  await user.click(actions);
  await user.click(
    screen.getByRole("menuitem", { name: "Stop using this guide" }),
  );
  await within(editor).findByRole("button", { name: "Use this guide" });
  expect(invoke).toHaveBeenCalledWith("stop_workflow_guide", {
    id: newGuide.id,
    requestId: expect.any(String),
  });

  await user.click(actions);
  await user.click(screen.getByRole("menuitem", { name: "Use this guide" }));
  await within(editor).findByText("Active workflow guide");
  expect(invoke).toHaveBeenCalledWith("choose_workflow_guide", {
    id: newGuide.id,
    requestId: expect.any(String),
  });
});

test("duplicates the saved draft without choosing it and opens the copy in Documents", async () => {
  const openDocument = vi.fn();
  renderInstructions([everydayGuide], everydayGuide.id, openDocument);
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "Open" }));
  const editor = await screen.findByRole("dialog", { name: "Workflow guide" });
  const body = within(editor).getByRole("textbox", { name: "Your thought" });
  fireEvent.change(body, { target: { value: "Use one Type tag." } });

  await user.click(
    within(editor).getByRole("button", { name: "Workflow guide actions" }),
  );
  await user.click(screen.getByRole("menuitem", { name: "Duplicate" }));
  await waitFor(() =>
    expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
      "value",
      "Everyday workflow copy",
    ),
  );
  expect(invoke).toHaveBeenCalledWith("duplicate_workflow_guide", {
    id: everydayGuide.id,
    requestId: expect.any(String),
  });
  expect(screen.getByRole("textbox", { name: "Your thought" })).toHaveProperty(
    "value",
    "Use one Type tag.",
  );
  expect(screen.getByRole("button", { name: "Use this guide" })).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith(
    "choose_workflow_guide",
    expect.anything(),
  );

  await user.click(
    screen.getByRole("button", { name: "Workflow guide actions" }),
  );
  await user.click(screen.getByRole("menuitem", { name: "Open in Documents" }));
  await waitFor(() => expect(openDocument).toHaveBeenCalledWith("copy-id"));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByText("Everyday workflow")).toBeTruthy();
});

async function trashOpenWorkflowGuide(
  user: ReturnType<typeof userEvent.setup>,
) {
  const editor = await screen.findByRole("dialog", { name: "Workflow guide" });
  await user.click(
    within(editor).getByRole("button", { name: "Workflow guide actions" }),
  );
  const menu = screen.getByRole("menu");
  const actions = within(menu).getAllByRole("menuitem");
  expect(actions.at(-1)?.textContent).toBe("Move to Trash");
  expect(within(menu).getByRole("separator")).toBeTruthy();
  await user.click(
    within(menu).getByRole("menuitem", { name: "Move to Trash" }),
  );
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
}

test("undoes moving the chosen guide to Trash and puts it back in use", async () => {
  renderInstructions([everydayGuide, revisedGuide], everydayGuide.id);
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "Open" }));
  await trashOpenWorkflowGuide(user);

  await screen.findByText("Everyday workflow was moved to Trash.");
  expect(screen.getByText("No guide")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Restore" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Choose" })).toBeTruthy();
  const status = await screen.findByText("Moved Everyday workflow to Trash");
  expect(status.closest('[role="status"]')).toBeTruthy();
  await user.click(screen.getByRole("button", { name: "Undo" }));

  await screen.findByText("Restored Everyday workflow");
  await screen.findByRole("button", { name: "Change" });
  expect(screen.getByText("Everyday workflow")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("trash_workflow_guide", {
    id: everydayGuide.id,
    requestId: expect.any(String),
  });
  expect(invoke).toHaveBeenCalledWith("undo_trash_workflow_guide", {
    id: everydayGuide.id,
    wasActive: true,
    projectIds: ["project-a", "project-b"],
    requestId: expect.any(String),
  });
});

test("restores a guide from its row without putting it back in use", async () => {
  renderInstructions([everydayGuide], everydayGuide.id);
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "Open" }));
  await trashOpenWorkflowGuide(user);
  await screen.findByText("Everyday workflow was moved to Trash.");
  expect(screen.getByText("No guide")).toBeTruthy();
  expect(screen.getByRole("button", { name: "New guide" })).toBeTruthy();
  await user.click(screen.getByRole("button", { name: "Choose" }));
  expect(screen.getByRole("menuitemradio", { checked: true }).textContent).toBe(
    "No guide",
  );
  await user.keyboard("{Escape}");

  await user.click(screen.getByRole("button", { name: "Restore" }));

  await screen.findByText("Restored Everyday workflow");
  await waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("heading", { level: 1, name: "Instructions" }),
    ),
  );
  expect(invoke).toHaveBeenCalledWith("set_document_trashed", {
    id: everydayGuide.id,
    trashed: false,
    requestId: expect.any(String),
  });
  await user.click(await screen.findByRole("button", { name: "Choose" }));
  expect(screen.getByRole("menuitemradio", { checked: true }).textContent).toBe(
    "No guide",
  );
  expect(
    screen.getByRole("menuitemradio", {
      name: "Everyday workflow",
      checked: false,
    }),
  ).toBeTruthy();
});

test("undoes moving an unused guide to Trash and keeps the current choice", async () => {
  renderInstructions([everydayGuide], everydayGuide.id);
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "Open" }));
  const editor = await screen.findByRole("dialog", { name: "Workflow guide" });
  await user.click(
    within(editor).getByRole("button", { name: "Workflow guide actions" }),
  );
  await user.click(screen.getByRole("menuitem", { name: "Duplicate" }));
  await screen.findByRole("button", { name: "Use this guide" });

  await trashOpenWorkflowGuide(user);
  const message = await screen.findByText(
    "Moved Everyday workflow copy to Trash",
  );
  expect(message.closest('[role="status"]')).toBeTruthy();
  await user.click(screen.getByRole("button", { name: "Undo" }));

  await screen.findByText("Restored Everyday workflow copy");
  expect(invoke).toHaveBeenCalledWith("undo_trash_workflow_guide", {
    id: "copy-id",
    wasActive: false,
    projectIds: [],
    requestId: expect.any(String),
  });
  await user.click(await screen.findByRole("button", { name: "Change" }));
  expect(screen.getByRole("menuitemradio", { checked: true }).textContent).toBe(
    "Everyday workflow",
  );
  expect(
    screen.getByRole("menuitemradio", {
      name: "Everyday workflow copy",
      checked: false,
    }),
  ).toBeTruthy();
});

test("the By Project shortcut scrolls to and focuses the Project list", async () => {
  renderInstructions();
  await screen.findByText("No active Projects.");
  const heading = screen.getByRole("heading", { name: "By Project" });
  heading.scrollIntoView = vi.fn();

  await userEvent
    .setup()
    .click(screen.getByRole("button", { name: "By Project" }));

  expect(heading.scrollIntoView).toHaveBeenCalledWith({ block: "center" });
  expect(document.activeElement).toBe(heading);
});

test.each(["Back", "Escape", "Back after archiving"])(
  "%s returns focus to the Project list",
  async (action) => {
    const signal = fakeChangeSignal();
    let archived = false;
    renderInstructions(
      [everydayGuide],
      everydayGuide.id,
      vi.fn(),
      (command) => {
        if (command === "project_instructions_summaries")
          return [
            {
              project_id: "billing",
              project_name: "Billing",
              archived,
              guide_mode: "inherit",
              guide_id: null,
              guide_title: null,
              has_trashed_guide: false,
              topic_count: 0,
              trashed_topic_count: 0,
            },
          ];
        if (command === "project_instructions")
          return {
            project_id: "billing",
            project_name: "Billing",
            archived,
            guide_mode: "inherit",
            guide_id: null,
            trashed_guide: null,
            effective_guide: everydayGuide,
            topics: [],
          };
        return undefined;
      },
      signal,
    );

    const user = userEvent.setup();
    const opener = { name: "Open instructions for Billing" };
    await user.click(await screen.findByRole("button", opener));
    await screen.findByRole("heading", { level: 1, name: "Billing" });
    await screen.findByRole("button", { name: "Change Workflow guide" });
    if (action === "Back after archiving") {
      archived = true;
      act(() => signal.change());
      await waitFor(() =>
        expect(
          screen.queryByRole("button", { name: "Change Workflow guide" }),
        ).toBeNull(),
      );
    }

    if (action === "Escape") await user.keyboard("{Escape}");
    else
      await user.click(
        screen.getByRole("button", { name: "Back to Instructions" }),
      );

    const target =
      action === "Back after archiving"
        ? await screen.findByRole("heading", { name: "By Project" })
        : await screen.findByRole("button", opener);
    expect(document.activeElement).toBe(target);
  },
);

test("Project topic Capture starts empty and saves the selected mode for its Project", async () => {
  const signal = fakeChangeSignal();
  const projectId = "billing";
  const topic = "tickets";
  const seed = {
    ...newGuide,
    id: "billing-tickets",
    project_id: projectId,
    title: "Instructions for tickets",
    heading: "Instructions for tickets",
    role: { kind: "instructions", topic },
    body: "",
    instruction_mode: "append",
  };
  let projectTopic: typeof seed | null = null;
  renderInstructions(
    [everydayGuide],
    everydayGuide.id,
    vi.fn(),
    (command, args) => {
      switch (command) {
        case "project_instructions_summaries":
          return [
            {
              project_id: projectId,
              project_name: "Billing",
              archived: false,
              guide_mode: "inherit",
              guide_id: null,
              guide_title: null,
              has_trashed_guide: false,
              topic_count: Number(projectTopic !== null),
              trashed_topic_count: 0,
            },
          ];
        case "project_instructions":
          return {
            project_id: projectId,
            project_name: "Billing",
            archived: false,
            guide_mode: "inherit",
            guide_id: null,
            trashed_guide: null,
            effective_guide: everydayGuide,
            topics: [
              {
                topic,
                document: projectTopic,
                instruction_mode: projectTopic?.instruction_mode ?? null,
                trashed: projectTopic?.trashed ?? false,
                first_line: projectTopic?.body ?? "",
                workspace_has_instructions: true,
                workspace_first_line: "Workspace starter goes here.",
              },
            ],
          };
        case "create_project_topic_instructions":
          projectTopic = seed;
          return projectTopic;
        case "set_project_topic_mode":
          if (args && "mode" in args) {
            projectTopic = {
              ...(projectTopic ?? seed),
              instruction_mode: String(args.mode),
            };
            return projectTopic;
          }
          break;
        case "show_document":
          if (args && "id" in args && args.id === seed.id) return projectTopic;
          break;
        case "document_version":
          if (args && "id" in args && args.id === seed.id)
            return [seed.updated_at, false];
          break;
        case "save_document":
          if (args && "body" in args && "id" in args && args.id === seed.id) {
            projectTopic = {
              ...(projectTopic ?? seed),
              body: String(args.body),
              updated_at: updatedAt,
            };
            return projectTopic;
          }
          break;
      }
      return undefined;
    },
    signal,
  );
  const user = userEvent.setup();
  await user.click(
    await screen.findByRole("button", {
      name: "Open instructions for Billing",
    }),
  );
  expect(await screen.findByText(/Workspace starter goes here/)).toBeTruthy();
  await user.click(
    screen.getByRole("button", { name: "Add instructions for tickets" }),
  );

  const dialog = await screen.findByRole("dialog", { name: "Instructions" });
  const editor = within(dialog).getByRole("textbox", { name: "Your thought" });
  expect(editor).toHaveProperty("value", "");
  expect(editor.getAttribute("placeholder")).toMatch(
    /Add instructions for Billing/,
  );
  expect(invoke).toHaveBeenCalledWith("create_project_topic_instructions", {
    projectId,
    topic,
    requestId: expect.any(String),
  });
  fireEvent.change(editor, { target: { value: "Link the public issue." } });
  await user.click(
    within(dialog).getByRole("radio", { name: "Replace Workspace" }),
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("set_project_topic_mode", {
      projectId,
      topic,
      documentId: seed.id,
      mode: "replace",
      requestId: expect.any(String),
    }),
  );
  await waitFor(() =>
    expect(
      within(dialog)
        .getByRole("radio", { name: "Replace Workspace" })
        .getAttribute("aria-checked"),
    ).toBe("true"),
  );
  await user.click(within(dialog).getByRole("button", { name: "Close" }));
  expect(await screen.findByText("Link the public issue.")).toBeTruthy();
  const open = screen.getByRole("button", {
    name: "Edit instructions for tickets",
  });
  await waitFor(() => expect(document.activeElement).toBe(open));
  await user.click(
    await screen.findByRole("button", {
      name: "How Tickets instructions apply: Replaces Workspace",
    }),
  );
  await user.click(
    await screen.findByRole("menuitemradio", { name: /^Add to Workspace/ }),
  );
  expect(
    await screen.findByRole("button", {
      name: "How Tickets instructions apply: Adds to Workspace",
    }),
  ).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();

  expect(open.textContent).toBe("Edit");
  open.focus();
  await user.keyboard("{Enter}");
  const reopened = await screen.findByRole("dialog", { name: "Instructions" });
  expect(
    within(reopened).getByRole("textbox", { name: "Your thought" }),
  ).toHaveProperty("value", "Link the public issue.");
  await user.click(within(reopened).getByRole("button", { name: "Close" }));
  await waitFor(() => expect(document.activeElement).toBe(open));

  await user.click(screen.getByText("Link the public issue.", { exact: true }));
  const fromRow = await screen.findByRole("dialog", { name: "Instructions" });
  await user.click(within(fromRow).getByRole("button", { name: "Close" }));
  await waitFor(() => expect(document.activeElement).toBe(open));

  await user.click(open);
  const beforeTrash = await screen.findByRole("dialog", {
    name: "Instructions",
  });
  // A synced Trash change can replace the opener while Capture is still open.
  projectTopic = { ...(projectTopic ?? seed), trashed: true };
  act(() => signal.change());
  await waitFor(() => expect(open.isConnected).toBe(false));
  await user.click(within(beforeTrash).getByRole("button", { name: "Close" }));
  const restore = await screen.findByRole("button", {
    name: "Restore instructions for tickets",
  });
  await waitFor(() => expect(document.activeElement).toBe(restore));
});

test("trashing a Project’s guide offers plain Restore and Undo of the selection", async () => {
  let trashed = false;
  let guideMode: "inherit" | "guide" | "none" = "inherit";
  renderInstructions(
    [everydayGuide, revisedGuide],
    everydayGuide.id,
    vi.fn(),
    (command, args) => {
      switch (command) {
        case "project_instructions_summaries":
          return [
            {
              project_id: "billing",
              project_name: "Billing",
              archived: false,
              guide_mode: guideMode,
              guide_id: guideMode === "guide" ? revisedGuide.id : null,
              guide_title: guideMode === "guide" ? revisedGuide.heading : null,
              has_trashed_guide: trashed,
              topic_count: 0,
              trashed_topic_count: 0,
            },
          ];
        case "project_instructions":
          return {
            project_id: "billing",
            project_name: "Billing",
            archived: false,
            guide_mode: guideMode,
            guide_id: guideMode === "guide" ? revisedGuide.id : null,
            trashed_guide: trashed ? revisedGuide : null,
            effective_guide:
              guideMode === "guide"
                ? revisedGuide
                : guideMode === "inherit"
                  ? everydayGuide
                  : null,
            topics: [],
          };
        case "choose_project_workflow_guide":
          guideMode = "guide";
          return null;
        case "trash_workflow_guide":
          trashed = true;
          guideMode = "none";
          return { was_active: false, project_ids: ["billing"] };
        case "undo_trash_workflow_guide":
          trashed = false;
          guideMode = "guide";
          return null;
        case "set_document_trashed":
          if (args && "id" in args && args.id === revisedGuide.id) {
            trashed = false;
            return revisedGuide;
          }
          break;
      }
      return undefined;
    },
  );
  const user = userEvent.setup();
  await user.click(
    await screen.findByRole("button", {
      name: "Open instructions for Billing",
    }),
  );
  await user.click(
    await screen.findByRole("button", { name: "Change Workflow guide" }),
  );
  await user.click(
    await screen.findByRole("menuitemradio", { name: "Revised workflow" }),
  );
  expect(invoke).toHaveBeenCalledWith("choose_project_workflow_guide", {
    projectId: "billing",
    choice: { mode: "guide", guide_id: revisedGuide.id },
    requestId: expect.any(String),
  });
  const region = within(screen.getByRole("region", { name: "Workflow guide" }));
  await region.findByText("Revised workflow");
  async function trashGuide() {
    await user.click(region.getByRole("button", { name: "Open" }));
    const guide = await screen.findByRole("dialog", { name: "Workflow guide" });
    await user.click(
      within(guide).getByRole("button", { name: "Workflow guide actions" }),
    );
    await user.click(
      await screen.findByRole("menuitem", { name: "Move to Trash" }),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await region.findByText("No guide");
    await region.findByText(/Revised workflow.*moved to Trash/);
  }
  await trashGuide();
  await user.click(screen.getByRole("button", { name: "Undo" }));
  expect(invoke).toHaveBeenCalledWith("undo_trash_workflow_guide", {
    id: revisedGuide.id,
    projectIds: ["billing"],
    wasActive: false,
    requestId: expect.any(String),
  });
  await region.findByText("Revised workflow");

  await trashGuide();
  await user.click(region.getByRole("button", { name: "Restore" }));
  await waitFor(() =>
    expect(region.queryByRole("button", { name: "Restore" })).toBeNull(),
  );
  expect(region.getByText("No guide")).toBeTruthy();
});

test("keeps a Workflow guide draft open if the Project is archived from another desktop", async () => {
  const signal = fakeChangeSignal();
  let archived = false;
  const details = {
    project_id: "billing",
    project_name: "Billing",
    guide_mode: "guide",
    guide_id: everydayGuide.id,
  };
  renderInstructions(
    [everydayGuide],
    everydayGuide.id,
    vi.fn(),
    (command) => {
      if (command === "project_instructions_summaries") {
        return [
          {
            ...details,
            archived,
            guide_title: everydayGuide.title,
            has_trashed_guide: false,
            topic_count: 0,
            trashed_topic_count: 0,
          },
        ];
      }
      if (command === "project_instructions") {
        return {
          ...details,
          archived,
          trashed_guide: null,
          effective_guide: everydayGuide,
          topics: [],
        };
      }
      return undefined;
    },
    signal,
  );
  fireEvent.click(
    await screen.findByRole("button", {
      name: "Open instructions for Billing",
    }),
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Open$/ }));
  const editor = await screen.findByRole("textbox", { name: "Your thought" });
  fireEvent.change(editor, {
    target: { value: "Draft sent before archiving." },
  });

  archived = true;
  act(() => signal.change());
  await screen.findByText(
    "Billing is archived. Reactivate this Project to edit its instructions.",
  );
  expect(screen.getByRole("textbox", { name: "Your thought" })).toBe(editor);
  expect(editor).toHaveProperty("value", "Draft sent before archiving.");
  expect(editor).toHaveProperty("readOnly", true);
  expect(
    vi
      .mocked(invoke)
      .mock.calls.some(([command]) => command === "save_document"),
  ).toBe(false);

  archived = false;
  act(() => signal.change());
  await waitFor(() => expect(editor).toHaveProperty("readOnly", false));
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith(
      "save_document",
      expect.objectContaining({
        id: everydayGuide.id,
        body: "Draft sent before archiving.",
      }),
    ),
  );
});
