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
import { afterEach, expect, test, vi } from "vitest";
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

function renderInstructions() {
  let guide: typeof newGuide | undefined;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    switch (command) {
      case "workspace_instructions":
        return {
          active_guide_id: guide?.id ?? null,
          guides: guide ? [guide] : [],
          trashed_guide: null,
          topics: [],
        };
      case "create_workflow_guide":
        guide = newGuide;
        return guide;
      case "save_document":
        if (!args || !("title" in args) || !("body" in args))
          throw new Error("Expected the guide title and body");
        guide = {
          ...newGuide,
          title: String(args.title),
          heading: String(args.title),
          body: String(args.body),
          updated_at: updatedAt,
        };
        return guide;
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
      <SettingsView selected="instructions" onRestore={async () => {}} />
    </TestReads>,
  );
}

test("writes the first guide from the Workspace outline and reopens the saved edits", async () => {
  renderInstructions();
  expect(
    screen.getByRole("heading", { level: 1, name: "Instructions" }),
  ).toBeTruthy();
  await screen.findByText("No workflow guide yet");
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
