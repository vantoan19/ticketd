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
import { StatusLineRegion } from "@/components/ui/status-line";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TicketTypesPage } from "./TicketTypesPage";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  invoke.mockReset();
});

test("a first type names older computers before creation and offers Undo", async () => {
  const bug = {
    id: "bugs",
    name: "Bug",
    icon: "",
    color: "neutral",
    about: "",
    description: "",
    agent_id: null,
    instructions: "",
  };
  const empty = { ticket_types: [] };
  const preview = {
    basis: "keep-this-review",
    affected_tickets: 0,
    older_devices: [
      {
        id: "mini",
        name: "Mac mini",
        code: "MM",
        last_synced_at: null,
        this: false,
      },
    ],
    inactive_devices: [],
  };
  let setup: { ticket_types: (typeof bug)[] } = empty;
  invoke.mockImplementation(async (command) => {
    switch (command) {
      case "workflow_setup":
        return setup;
      case "workflow_counts":
        return { ticket_types: {} };
      case "preview_setup":
        return preview;
      case "change_setup":
        setup = { ticket_types: [bug] };
        return {
          kind: "applied",
          change: "create-bug",
          setup,
          affected_tickets: 0,
        };
      case "undo_setup":
        setup = empty;
        return { setup, restored_tickets: 0, skipped_tickets: [] };
      case "agent_list":
      case "workspace_fields":
        return [];
      default:
        throw new Error(`Unexpected command ${command}`);
    }
  });
  render(
    <TestReads>
      <StatusLineRegion>
        <TicketTypesPage />
      </StatusLineRegion>
    </TestReads>,
  );

  fireEvent.click(await screen.findByRole("button", { name: "New type" }));
  const dialog = screen.getByRole("dialog");
  fireEvent.change(within(dialog).getByLabelText("Name"), {
    target: { value: "Bug" },
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Create type" }));
  expect(await within(dialog).findByText(/Mac mini/)).toBeTruthy();
  expect(
    invoke.mock.calls.some(([command]) => command === "change_setup"),
  ).toBe(false);
  fireEvent.click(within(dialog).getByRole("button", { name: "Create type" }));
  expect(
    await screen.findByRole("heading", { name: "Bug", level: 1 }),
  ).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("change_setup", {
    requestId: expect.any(String),
    request: {
      basis: "keep-this-review",
      changes: [{ kind: "save_type", id: null, entries: { name: "Bug" } }],
    },
  });
  const undo = await screen.findByRole("button", { name: "Undo" });
  await act(async () => {
    fireEvent.click(undo);
  });
  expect(
    await screen.findByRole("heading", { name: "Ticket types", level: 1 }),
  ).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("undo_setup", {
    requestId: expect.any(String),
    change: "create-bug",
  });
});

test("deleting a type refreshes the review when usage changes and preserves a newer assignment on Undo", async () => {
  const design = {
    id: "design",
    name: "Design",
    icon: "pen_tool",
    color: "purple",
    about: "",
    description: "",
    agent_id: null,
    instructions: "",
  };
  const preview = {
    basis: "design-before",
    affected_tickets: 3,
    older_devices: [],
    inactive_devices: [],
  };
  let setup = { ticket_types: [design] };
  invoke.mockImplementation(async (command, args) => {
    switch (command) {
      case "workflow_setup":
        return setup;
      case "workflow_counts":
        return { ticket_types: { design: 3 } };
      case "preview_setup":
        return preview;
      case "agent_list":
      case "workspace_fields":
        return [];
      case "change_setup":
        if (args?.request.basis === "design-before") {
          return {
            kind: "review",
            ...preview,
            basis: "design-after",
            affected_tickets: 4,
          };
        }
        setup = { ticket_types: [] };
        return {
          kind: "applied",
          change: "delete-design",
          setup,
          affected_tickets: 4,
        };
      case "undo_setup":
        setup = { ticket_types: [design] };
        return { setup, restored_tickets: 3, skipped_tickets: ["T-W42"] };
      default:
        throw new Error(`Unexpected command ${command}`);
    }
  });
  render(
    <TestReads>
      <StatusLineRegion>
        <TicketTypesPage />
      </StatusLineRegion>
    </TestReads>,
  );

  fireEvent.click(await screen.findByRole("button", { name: "Open Design" }));
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "More for Design" }),
    {
      key: "Enter",
    },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Delete type…" }),
  );
  const dialog = await screen.findByRole("dialog", { name: "Delete Design?" });
  expect(
    await within(dialog).findByText(/3 tickets will have no type/),
  ).toBeTruthy();
  const deleteType = within(dialog).getByRole("button", {
    name: "Delete type",
  });
  fireEvent.click(deleteType);
  expect(
    await within(dialog).findByText(/4 tickets will have no type/),
  ).toBeTruthy();
  fireEvent.click(deleteType);
  expect(await screen.findByText("No ticket types yet.")).toBeTruthy();
  const undo = await screen.findByRole("button", { name: "Undo" });
  await act(async () => {
    fireEvent.click(undo);
  });
  expect(
    await screen.findByRole("button", { name: "Open Design" }),
  ).toBeTruthy();
  expect(
    await screen.findByText("Undone. 1 ticket kept its newer type."),
  ).toBeTruthy();
});

test("a type changes the Workspace field placement with one undoable write", async () => {
  const bug = {
    id: "bugs",
    name: "Bug",
    icon: "bug",
    color: "red",
    about: "",
    description: "",
    instructions: "",
    agent_id: null,
  };
  const setup = { ticket_types: [bug] };
  let placement: string[] = [];
  invoke.mockImplementation(async (command, args) => {
    switch (command) {
      case "workflow_setup":
        return setup;
      case "workflow_counts":
        return { ticket_types: {} };
      case "agent_list":
        return [];
      case "workspace_fields":
        return [
          {
            id: "severity",
            name: "Severity",
            type: "text",
            workspace: true,
            types: placement,
            on_cards: false,
            tickets: 0,
            kept: 0,
          },
        ];
      case "change_setup":
        expect(args?.request.changes).toEqual([
          { kind: "set_type_fields", id: "bugs", field_ids: ["severity"] },
        ]);
        placement = ["bugs"];
        return {
          kind: "applied",
          change: "bug-fields",
          setup,
          affected_tickets: 0,
        };
      case "undo_setup":
        expect(args?.change).toBe("bug-fields");
        placement = [];
        return { setup, restored_tickets: 0, skipped_tickets: [] };
      default:
        throw new Error(`Unexpected command ${command}`);
    }
  });
  render(
    <TestReads>
      <StatusLineRegion>
        <TicketTypesPage />
      </StatusLineRegion>
    </TestReads>,
  );

  fireEvent.click(await screen.findByRole("button", { name: "Open Bug" }));
  const field = await screen.findByRole("switch", {
    name: "Bug has Severity",
    checked: false,
  });
  fireEvent.click(field);
  expect(
    await screen.findByRole("switch", {
      name: "Bug has Severity",
      checked: true,
    }),
  ).toBeTruthy();
  const undo = await screen.findByRole("button", { name: "Undo" });
  await act(async () => {
    fireEvent.click(undo);
  });
  expect(
    await screen.findByRole("switch", {
      name: "Bug has Severity",
      checked: false,
    }),
  ).toBeTruthy();
});

test("a new type can create and follow a new workflow in one setup write", async () => {
  const bug = {
    id: "bugs",
    name: "Bug",
    about: "",
    icon: "",
    color: "neutral",
    description: "",
    instructions: "",
    agent_id: null,
    workflow_id: null,
  };
  const setup = { ticket_types: [], workflows: [] };
  invoke.mockImplementation(async (command, args) => {
    switch (command) {
      case "workflow_setup":
        return setup;
      case "workflow_counts":
        return { ticket_types: {}, steps: {} };
      case "preview_setup":
        return {
          basis: "new-type-with-workflow",
          affected_tickets: 0,
          requires_review: false,
          older_devices: [],
          inactive_devices: [],
          mappings: [],
          automations_paused: 0,
        };
      case "change_setup": {
        const newWorkflow = args.request.changes.find(
          ({ kind }: { kind: string }) => kind === "save_workflow",
        );
        return {
          kind: "applied",
          change: "created-bug",
          affected_tickets: 0,
          setup: {
            ticket_types: [{ ...bug, workflow_id: newWorkflow?.id }],
            workflows: [
              {
                id: newWorkflow?.id,
                name: "Bug Fixing",
                about: "",
                steps: [],
                project_id: null,
                copy_of: null,
              },
            ],
          },
        };
      }
      case "agent_list":
      case "workspace_fields":
        return [];
      default:
        throw new Error(`Unexpected command ${command}`);
    }
  });
  render(
    <TestReads>
      <StatusLineRegion>
        <TicketTypesPage />
      </StatusLineRegion>
    </TestReads>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "New type" }));
  const dialog = screen.getByRole("dialog");
  fireEvent.change(within(dialog).getByLabelText("Name"), {
    target: { value: "Bug" },
  });
  fireEvent.keyDown(
    within(dialog).getByRole("combobox", { name: "Workflow" }),
    { key: "Enter" },
  );
  fireEvent.click(await screen.findByRole("option", { name: "New workflow…" }));
  fireEvent.change(within(dialog).getByLabelText("Workflow name"), {
    target: { value: "Bug Fixing" },
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Create type" }));
  await screen.findByRole("heading", { name: "Bug", level: 1 });
  const writes = invoke.mock.calls.filter(
    ([command]) => command === "change_setup",
  );
  expect(writes).toHaveLength(1);
  const changes = writes[0]?.[1].request.changes;
  const workflow = changes.find(
    ({ kind }: { kind: string }) => kind === "save_workflow",
  );
  expect(workflow).toMatchObject({
    id: expect.any(String),
    name: "Bug Fixing",
  });
  expect(changes).toEqual(
    expect.arrayContaining([
      { kind: "save_type", id: null, entries: { name: "Bug" } },
      {
        kind: "save_step",
        workflow: workflow.id,
        entries: { name: "Todo", kind: "Todo", start: true },
      },
      {
        kind: "save_step",
        workflow: workflow.id,
        entries: { name: "Done", kind: "Done" },
      },
      { kind: "follow", ticket_type: "Bug", workflow: workflow.id },
    ]),
  );
});

test("the selected color stays named and checked after choosing another color and undoing it", async () => {
  const bug = {
    id: "bug",
    name: "Bug",
    icon: "bug",
    color: "red",
    about: "",
    description: "",
    agent_id: null,
    instructions: "",
  };
  let setup = { ticket_types: [bug] };
  invoke.mockImplementation(async (command, args) => {
    switch (command) {
      case "workflow_setup":
        return setup;
      case "workflow_counts":
        return { ticket_types: { bug: 8 } };
      case "agent_list":
      case "workspace_fields":
        return [];
      case "change_setup":
        setup = {
          ticket_types: [
            { ...bug, color: args.request.changes[0].entries.color },
          ],
        };
        return {
          kind: "applied",
          change: "bug-color",
          setup,
          affected_tickets: 0,
        };
      case "undo_setup":
        setup = { ticket_types: [bug] };
        return { setup, restored_tickets: 0, skipped_tickets: [] };
      default:
        throw new Error(`Unexpected command ${command}`);
    }
  });
  render(
    <TestReads>
      <StatusLineRegion>
        <TicketTypesPage />
      </StatusLineRegion>
    </TestReads>,
  );

  fireEvent.click(await screen.findByRole("button", { name: "Open Bug" }));
  const colors = await screen.findByRole("radiogroup", { name: "Color" });
  expect(screen.getByText("Red")).toBeTruthy();
  expect(
    within(colors).getByRole("radio", { name: "Red", checked: true }),
  ).toBeTruthy();
  fireEvent.click(within(colors).getByRole("radio", { name: "Purple" }));
  const undo = await screen.findByRole("button", { name: "Undo" });
  undo.focus();
  expect(screen.getByText("Purple")).toBeTruthy();
  expect(
    within(colors).getByRole("radio", { name: "Purple", checked: true }),
  ).toBeTruthy();
  await act(async () => {
    fireEvent.click(undo);
  });
  expect(await screen.findByText("Red")).toBeTruthy();
  expect(
    within(colors).getByRole("radio", { name: "Red", checked: true }),
  ).toBeTruthy();
});
