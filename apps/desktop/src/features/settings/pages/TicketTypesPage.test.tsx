// @vitest-environment jsdom
import { fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TicketTypesPage } from "./TicketTypesPage";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

afterEach(() => invoke.mockReset());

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
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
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
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
  expect(
    await screen.findByRole("button", { name: "Open Design" }),
  ).toBeTruthy();
  expect(
    await screen.findByText("Undone. 1 ticket kept its newer type."),
  ).toBeTruthy();
});
