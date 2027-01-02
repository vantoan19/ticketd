// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TestReads } from "@/lib/workspace-reads/testing";
import { StartPage } from "./StartPage";
import { TemplatesPage } from "./TemplatesPage";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  invoke.mockReset();
});

const file = JSON.stringify({
  ticketd: "template",
  format: 1,
  name: "Small fixes",
  version: 1,
  author: "Mika",
  for: "Fix bugs and check each one.",
  category: "engineering",
  types: [{ name: "Bug", workflow: "Bug Fixing" }],
  workflows: [
    {
      name: "Bug Fixing",
      steps: [
        { name: "Needs triage", kind: "Todo", start: true },
        { name: "Done", kind: "Done" },
      ],
    },
  ],
  tags: [{ name: "prod" }],
  examples: [
    {
      type: "Bug",
      title: "Export splits titles",
      says: ["Nobody reported this before."],
    },
  ],
});

const preview = {
  name: "Small fixes",
  basis: "reviewed",
  project: null,
  added: [{ part: "tags", name: "prod", detail: null }],
  existing: [{ part: "types", name: "Bug", detail: null }],
  unavailable: [],
  conflicts: [],
  omitted: [],
  setup: null,
  examples: [],
};

function bridge(library: string[], types: unknown[] = []) {
  invoke.mockImplementation(async (command) => {
    switch (command) {
      case "template_library":
        return library;
      case "template_drafts":
        return [];
      case "workflow_setup":
        return { ticket_types: types, workflows: [], follows: [] };
      case "workflow_counts":
        return { ticket_types: { bugs: 8 } };
      case "preview_template":
        return preview;
      case "use_template":
        return { kind: "applied", id: "used", preview };
      case "undo_template":
        return { undone: "used" };
      default:
        throw new Error(`Unexpected command ${command}`);
    }
  });
}

const page = (children: React.ReactNode) =>
  render(
    <TestReads>
      <StatusLineRegion>{children}</StatusLineRegion>
    </TestReads>,
  );

const writes = () =>
  invoke.mock.calls.filter(([command]) =>
    ["use_template", "undo_template"].includes(command as string),
  );

test("looking inside writes nothing; the dialog says what is new and yours, then adds and undoes", async () => {
  bridge(
    [file],
    [
      {
        id: "bugs",
        name: "Bug",
        icon: "",
        color: "neutral",
        about: "",
        description: "",
        agent_id: null,
        instructions: "",
      },
    ],
  );
  page(<TemplatesPage />);
  fireEvent.click(await screen.findByRole("button", { name: /Small fixes/ }));
  expect(screen.getByText("Nobody reported this before.")).toBeTruthy();
  expect(writes()).toEqual([]);

  fireEvent.click(screen.getByRole("button", { name: "Use this template" }));
  const dialog = screen.getByRole("dialog");
  expect(
    await within(dialog).findByText(/Adds 1 tag\. You have Bug/),
  ).toBeTruthy();
  expect(within(dialog).getByText("8 tickets")).toBeTruthy();
  expect(within(dialog).getByText(/Your Bug stays as it is/)).toBeTruthy();
  expect(writes()).toEqual([]);

  fireEvent.click(
    within(dialog).getByRole("button", { name: /Use in Workspace/ }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
  await vi.waitFor(() => expect(writes()).toHaveLength(2));
  expect(writes()[0]![1]).toMatchObject({
    file,
    basis: "reviewed",
    choice: { project: null, take: [], without: [] },
  });
  expect(writes()[1]![1]).toMatchObject({ used: "used" });
});

test("an empty Workspace offers templates first, and today's guide without one", async () => {
  bridge([file]);
  page(<StartPage projects={[]} guide={<p>Create your first ticket</p>} />);
  expect(
    await screen.findByRole("heading", {
      name: "What kind of work do you do?",
    }),
  ).toBeTruthy();
  fireEvent.click(
    screen.getByRole("button", { name: "Start without a template" }),
  );
  expect(screen.getByText("Create your first ticket")).toBeTruthy();
});

test("with no templates to offer, an empty Workspace keeps the guide", async () => {
  bridge([]);
  page(<StartPage projects={[]} guide={<p>Create your first ticket</p>} />);
  await vi.waitFor(() =>
    expect(invoke.mock.calls.map(([command]) => command)).toContain(
      "template_library",
    ),
  );
  expect(screen.getByText("Create your first ticket")).toBeTruthy();
});
