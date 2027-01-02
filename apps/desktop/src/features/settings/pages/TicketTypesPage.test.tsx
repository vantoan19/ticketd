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

// A radio in the dialog's form measures itself.
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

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
  const dialog = await screen.findByRole("dialog", {
    name: "Delete the type Design?",
  });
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
  fireEvent.click(within(dialog).getByRole("radio", { name: "New workflow…" }));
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

test("only a used Type tag group offers a conversion review without writing", async () => {
  const offer = { group_name: "Type", ticket_count: 3, tag_count: 1 };
  let usedOnTickets = false;
  invoke.mockImplementation(async (command) => {
    switch (command) {
      case "ticket_tag_vocabulary":
        return { groups: [], tags: [], read_only: false };
      case "workflow_setup":
        return { ticket_types: [] };
      case "workflow_counts":
        return {
          ticket_types: {},
          ...(usedOnTickets && { tag_conversion_offer: offer }),
        };
      case "preview_setup":
        return {
          basis: "review",
          affected_tickets: 0,
          older_devices: [],
          inactive_devices: [],
          tag_conversion: {
            offer,
            ready: false,
            tags: [
              {
                tag_id: "testing",
                name: "test",
                ticket_count: 3,
                field_count: 1,
                automation_count: 2,
                keeps_chosen_type_count: 1,
                decision: null,
              },
            ],
          },
        };
      default:
        throw new Error(`Unexpected command ${command}`);
    }
  });
  const renderPage = () =>
    render(
      <TestReads>
        <StatusLineRegion>
          <TicketTypesPage />
        </StatusLineRegion>
      </TestReads>,
    );

  const empty = renderPage();
  await screen.findByText("No ticket types yet.");
  expect(screen.queryByRole("button", { name: "Review…" })).toBeNull();
  empty.unmount();

  usedOnTickets = true;
  renderPage();
  const review = await screen.findByRole("button", { name: "Review…" });
  expect(screen.getByText(/already sorts 3 tickets/)).toBeTruthy();
  fireEvent.click(review);

  const dialog = await screen.findByRole("dialog", {
    name: "Turn your Type tags into ticket types?",
  });
  expect(
    await within(dialog).findByText("Choose what “test” becomes"),
  ).toBeTruthy();
  expect(
    within(dialog)
      .getByRole("button", { name: "Turn 0 tags into types" })
      .hasAttribute("disabled"),
  ).toBe(true);
  expect(invoke).toHaveBeenCalledWith("preview_setup", {
    request: { changes: [{ kind: "take_tags", choices: [] }] },
  });
  expect(
    invoke.mock.calls.some(([command]) => command === "change_setup"),
  ).toBe(false);
});

test("converting Type tags reviews complete decisions and restores the offer on Undo", async () => {
  const offer = { group_name: "Type", ticket_count: 8, tag_count: 2 };
  const bug = {
    id: "bug-type",
    name: "Bug",
    icon: "",
    color: "red",
    about: "",
    description: "",
    agent_id: null,
    instructions: "",
  };
  const initial = { ticket_types: [bug] };
  const converted = {
    ticket_types: [{ ...bug, took_tags: ["defect"] }],
  };
  let setup = initial;
  let convertedTags = false;
  let attempts = 0;
  const older = {
    id: "mini",
    name: "Mac mini",
    code: "MM",
    last_synced_at: null,
    this: false,
  };
  const inactive = { ...older, id: "studio", name: "Mac Studio" };
  const defect = {
    tag_id: "defect",
    name: "defect",
    ticket_count: 5,
    field_count: 1,
    automation_count: 2,
    keeps_chosen_type_count: 1,
    decision: { kind: "existing_type", type_id: "bug-type" },
  };
  const testing = {
    tag_id: "testing",
    name: "test",
    ticket_count: 3,
    field_count: 0,
    automation_count: 0,
    keeps_chosen_type_count: 0,
    decision: null,
  };
  const choices = [
    { tag_id: "defect", decision: defect.decision },
    { tag_id: "testing", decision: { kind: "keep_tag" } },
  ];
  const preview = {
    basis: "proposed",
    affected_tickets: 0,
    older_devices: [older],
    inactive_devices: [inactive],
    tag_conversion: { offer, tags: [defect, testing], ready: false },
  };
  const doing = {
    id: "doing",
    name: "Doing",
    kind: "In progress",
    color: "neutral",
  };
  const testingStatus = { ...doing, id: "verify", name: "Verifying" };
  const reviewed = {
    ...preview,
    basis: "reviewed",
    affected_tickets: 5,
    mappings: [
      {
        key: "doing-fixing",
        source: doing,
        workflow_id: "fixing",
        count: 2,
        suggested: doing,
        choices: [doing, testingStatus],
      },
    ],
    tag_conversion: {
      ...preview.tag_conversion,
      ready: true,
      tags: [defect, { ...testing, decision: { kind: "keep_tag" } }],
    },
  };
  invoke.mockImplementation(async (command, args) => {
    switch (command) {
      case "ticket_tag_vocabulary":
        return { groups: [], tags: [], read_only: false };
      case "workflow_setup":
        return setup;
      case "workflow_counts":
        return {
          ticket_types: {},
          ...(!convertedTags && { tag_conversion_offer: offer }),
        };
      case "preview_setup":
        if (args?.request.changes[0].choices.length === 0) return preview;
        expect(args?.request.changes).toEqual([{ kind: "take_tags", choices }]);
        return reviewed;
      case "change_setup":
        expect(args?.request.changes).toEqual([{ kind: "take_tags", choices }]);
        attempts += 1;
        if (attempts === 1) {
          expect(args?.request.basis).toBe("reviewed");
          expect(args?.request.moves).toEqual({ "doing-fixing": "verify" });
          return {
            kind: "review",
            ...reviewed,
            basis: "refreshed",
            affected_tickets: 6,
            tag_conversion: {
              ...reviewed.tag_conversion,
              tags: [
                { ...defect, ticket_count: 6 },
                reviewed.tag_conversion.tags[1],
              ],
            },
          };
        }
        expect(args?.request.basis).toBe("refreshed");
        expect(args?.request.moves).toBeUndefined();
        if (attempts === 2) throw new Error("Restore point could not be saved");
        setup = converted;
        convertedTags = true;
        return {
          kind: "applied",
          setup,
          change: "converted",
          affected_tickets: 6,
        };
      case "undo_setup":
        expect(args?.change).toBe("converted");
        setup = initial;
        convertedTags = false;
        return { setup, restored_tickets: 6, skipped_tickets: [] };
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

  fireEvent.click(await screen.findByRole("button", { name: "Review…" }));
  const dialog = await screen.findByRole("dialog");
  expect(await within(dialog).findByText(/Mac mini/)).toBeTruthy();
  expect(within(dialog).getByText(/Mac Studio.*30 days/)).toBeTruthy();
  expect(within(dialog).getByText(/1 field.*2 Automations/)).toBeTruthy();
  expect(within(dialog).getByText(/1 ticket keeps its type/)).toBeTruthy();
  fireEvent.keyDown(
    within(dialog).getByRole("combobox", { name: "test becomes" }),
    { key: "Enter" },
  );
  fireEvent.click(await screen.findByRole("option", { name: "Stays a tag" }));
  const apply = () =>
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Turn 1 tag into a type" }),
    );
  apply();
  const status = await within(dialog).findByRole("combobox", {
    name: "New status for Doing",
  });
  expect(attempts).toBe(0);
  fireEvent.keyDown(status, { key: "Enter" });
  fireEvent.click(await screen.findByRole("option", { name: "Verifying" }));
  apply();
  expect(await within(dialog).findByText("6 tickets")).toBeTruthy();
  expect(attempts).toBe(1);
  apply();
  expect(
    await within(dialog).findByText(/turn the tags into ticket types/i),
  ).toBeTruthy();
  apply();
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
  await screen.findByRole("button", { name: "Review…" });
  const writeIds = invoke.mock.calls
    .filter(([command]) => command === "change_setup")
    .map(([, args]) => args?.requestId);
  expect(writeIds[1]).toBe(writeIds[2]);
});

test("a type that took a tag can be turned back through a reviewed change", async () => {
  const bug = {
    id: "bug-type",
    name: "Bug",
    icon: "",
    color: "red",
    about: "",
    description: "",
    agent_id: null,
    instructions: "",
    took_tags: ["bug"],
  };
  let setup = { ticket_types: [bug] };
  invoke.mockImplementation(async (command, args) => {
    switch (command) {
      case "workflow_setup":
        return setup;
      case "workflow_counts":
        return { ticket_types: { "bug-type": 3 } };
      case "agent_list":
      case "workspace_fields":
        return [];
      case "preview_setup":
        expect(args?.request.changes).toEqual([
          { kind: "turn_type_back_into_tag", id: bug.id },
        ]);
        return {
          basis: "back",
          affected_tickets: 3,
          older_devices: [],
          inactive_devices: [],
        };
      case "change_setup":
        expect(args?.request.basis).toBe("back");
        expect(args?.request.changes).toEqual([
          { kind: "turn_type_back_into_tag", id: bug.id },
        ]);
        setup = { ticket_types: [] };
        return { kind: "applied", change: "back", setup, affected_tickets: 3 };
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
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "More for Bug" }),
    { key: "Enter" },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Turn back into a tag…" }),
  );
  const dialog = await screen.findByRole("dialog", {
    name: "Turn Bug back into a tag?",
  });
  expect(
    await within(dialog).findByText(/3 tickets.*original tags/),
  ).toBeTruthy();
  expect(
    invoke.mock.calls.some(([command]) => command === "change_setup"),
  ).toBe(false);
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Turn back into a tag" }),
  );
  await screen.findByText("No ticket types yet.");
  expect(await screen.findByRole("button", { name: "Undo" })).toBeTruthy();
});

test("a starting description keeps pasted text and explains why it cannot take files", async () => {
  const bug = {
    id: "bugs",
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
        return { ticket_types: {} };
      case "agent_list":
      case "workspace_fields":
      case "draft_retentions":
        return [];
      case "change_setup": {
        const description = args?.request.changes[0].entries.description;
        if (typeof description !== "string")
          throw new Error("Expected a starting description");
        setup = { ticket_types: [{ ...bug, description }] };
        return {
          kind: "applied",
          change: "edit-bug",
          setup,
          affected_tickets: 0,
        };
      }
      default:
        return null;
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
  const region = await screen.findByRole("region", {
    name: "Description starts with",
  });
  const editor = within(region).getByRole("textbox");
  const screenshot = new File(["synthetic"], "proof.png", {
    type: "image/png",
  });
  const fileItem = {
    kind: "file",
    type: "image/png",
    getAsFile: () => screenshot,
  };
  const link = "[Steps](https://example.invalid/steps)";
  expect(
    within(region).queryByRole("button", { name: "Insert attachment" }),
  ).toBeNull();

  fireEvent.drop(editor, {
    dataTransfer: { types: ["Files"], files: [screenshot] },
  });
  expect(
    await screen.findByText("Add attachments after creating the ticket."),
  ).toBeTruthy();
  fireEvent.paste(editor, {
    clipboardData: { items: [fileItem], getData: () => "" },
  });
  fireEvent.click(
    within(region).getByRole("button", { name: "Edit Markdown source" }),
  );
  const source = await within(region).findByRole("textbox", {
    name: "Description starts with source",
  });
  fireEvent.paste(source, {
    clipboardData: {
      items: [fileItem],
      getData: (type: string) => (type === "text/plain" ? link : ""),
    },
  });
  const save = await screen.findByRole("button", { name: "Save changes" });
  await act(async () => {
    fireEvent.click(save);
  });
  expect(setup.ticket_types[0]?.description.trim()).toBe(link);
  expect(
    invoke.mock.calls.some(
      ([command]) =>
        command === "capture_attachment" || command === "import_attachment",
    ),
  ).toBe(false);
  expect(screen.queryByRole("dialog", { name: "Attach file" })).toBeNull();
});

test("a starting description is kept when Back comes before Save changes", async () => {
  const bug = {
    id: "bugs",
    name: "Bug",
    icon: "bug",
    color: "red",
    about: "",
    description: "",
    agent_id: null,
    instructions: "",
  };
  const written: unknown[] = [];
  invoke.mockImplementation(async (command, args) => {
    switch (command) {
      case "workflow_setup":
        return { ticket_types: [bug] };
      case "workflow_counts":
        return { ticket_types: {} };
      case "agent_list":
      case "workspace_fields":
      case "draft_retentions":
        return [];
      case "change_setup":
        written.push(args?.request.changes[0].entries.description);
        return {
          kind: "applied",
          change: "edit-bug",
          setup: { ticket_types: [bug] },
          affected_tickets: 0,
        };
      default:
        return null;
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
  const region = await screen.findByRole("region", {
    name: "Description starts with",
  });
  fireEvent.click(
    await within(region).findByRole("button", { name: "Edit Markdown source" }),
  );
  fireEvent.paste(
    await within(region).findByRole("textbox", {
      name: "Description starts with source",
    }),
    {
      clipboardData: {
        items: [],
        getData: (type: string) =>
          type === "text/plain" ? "Steps to see it" : "",
      },
    },
  );
  // Escape is Back, with the box still holding the focus.
  await act(async () => {
    fireEvent.keyDown(window, { key: "Escape" });
  });

  expect(
    screen.queryByRole("region", { name: "Description starts with" }),
  ).toBeNull();
  await waitFor(() => expect(written.length).toBe(1));
  expect(String(written[0]).trim()).toBe("Steps to see it");
});
