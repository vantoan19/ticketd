// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { DocumentNavigation } from "@/features/documents/navigation";
import { TestReads } from "@/lib/workspace-reads/testing";
import { SettingsView } from "../SettingsView";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/features/markdown/LazyMarkdownEditor", () => ({
  LazyMarkdownEditor: ({
    value,
    onChange,
  }: {
    value: string;
    onChange: (value: string) => void;
  }) => (
    <textarea
      aria-label="Your thought"
      value={value}
      onChange={(event) => onChange(event.target.value)}
    />
  ),
}));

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
) {
  const guides = [...initialGuides];
  let activeGuideId = initialActiveId;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const id = args && "id" in args ? args.id : undefined;
    const guide = guides.find((item) => item.id === id);
    switch (command) {
      case "workspace_instructions":
        return {
          active_guide_id: activeGuideId,
          guides: [...guides],
          trashed_guide: null,
          topics: [],
        };
      case "create_workflow_guide":
        if (guides.length === 0) activeGuideId = newGuide.id;
        guides.push(newGuide);
        return newGuide;
      case "choose_workflow_guide":
        if (id !== null && !guide) throw new Error("Expected a guide choice");
        activeGuideId = guide?.id ?? null;
        return null;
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
    <TestReads>
      <DocumentNavigation value={openDocument}>
        <SettingsView selected="instructions" onRestore={async () => {}} />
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
  expect(invoke).toHaveBeenCalledWith("choose_workflow_guide", {
    id: null,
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
