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
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import type { Project, Ticket } from "@/lib/api/client";
import type { ProjectFieldDetail } from "@/lib/api/project-fields";
import type { TicketType } from "@/lib/api/ticket-types";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { compactFixture } from "@/test/ticket-row-fixtures";
import { TestReads } from "@/lib/workspace-reads/testing";
import { FieldsStudio } from "./FieldsStudio";

const bridge = vi.hoisted(() => ({
  calls: [] as [string, Record<string, unknown>][],
  answer: (() => undefined) as (
    command: string,
    args: Record<string, unknown>,
  ) => unknown,
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: Record<string, unknown>) => {
    if (command === "workspace_change_token") return 1;
    bridge.calls.push([command, args]);
    return bridge.answer(command, args);
  },
}));

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const def = (
  id: string,
  name: string,
  more: Partial<ProjectFieldDetail> = {},
): ProjectFieldDetail => ({
  id,
  name,
  type: "text",
  on_cards: false,
  types: [],
  tickets: 0,
  kept: 0,
  options: [],
  ...more,
});

let fields: ProjectFieldDetail[];
let typeTags: string[];
let ticketTypes: TicketType[];
let groups: { id: string; name: string; scope?: string[] }[];
const sample = compactFixture({
  id: "t1",
  reference: "T-KQ1",
  title: "Announce the paper collection",
  status: "In progress",
  tags: [],
  project_id: "p1",
  plan_id: null,
  trashed: false,
  fields: [{ id: "w", name: "Word count", type: "number", value: 450 }],
  availability: null,
  parent: null,
  prerequisites: [],
} as unknown as Ticket);
const writes = () =>
  bridge.calls.filter(
    ([command]) =>
      !/^(project_fields|excluded_project_fields|workflow_setup|find_ticket_rows|agent_list|ticket_tag_vocabulary|list_plans|project_icon)$/.test(
        command,
      ),
  );

beforeEach(() => {
  fields = [
    def("h", "Headline"),
    def("w", "Word count", { type: "number", tickets: 5 }),
  ];
  typeTags = ["bug", "task"];
  ticketTypes = [];
  groups = [{ id: "g", name: "Type" }];
  bridge.calls = [];
  bridge.answer = (command) => {
    if (command === "workflow_setup") return { ticket_types: ticketTypes };
    if (command === "excluded_project_fields") return [];
    if (command === "find_ticket_rows")
      return { rows: [sample], next_offset: null };
    if (command === "agent_list" || command === "list_plans") return [];
    if (command === "ticket_tag_vocabulary")
      return {
        groups,
        tags: typeTags.map((name) => ({
          id: name,
          name,
          group_id: "g",
          ...(ticketTypes.some((type) => type.name.toLowerCase() === name) && {
            converted_to_type: true,
          }),
        })),
        read_only: false,
      };
    if (/^delete_/.test(command))
      return { id: "w", name: "Word count", tickets: 5 };
    // As the core sends it: a field without options leaves them out.
    return fields.map(({ options, ...field }) =>
      options.length ? { ...field, options } : field,
    );
  };
});
afterEach(cleanup);

const project: Project = {
  id: "p1",
  name: "Marketing",
  path: "",
  paths: [],
};
const other: Project = {
  id: "p2",
  name: "Mori",
  path: "",
  paths: [],
  fields: [
    {
      id: "c",
      name: "Channel",
      type: "single",
      on_cards: false,
      types: [],
      options: [],
    },
  ],
};

async function open(projects: Project[] = [project, other]) {
  render(
    <TestReads signal={fakeChangeSignal()}>
      <StatusLineRegion>
        <FieldsStudio project={project} projects={projects} />
      </StatusLineRegion>
    </TestReads>,
  );
  await screen.findAllByText("T-KQ1");
  await screen.findByRole("button", { name: /^Headline, Text/ });
}
const press = async (name: string | RegExp) => {
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name }));
  });
};
const row = (name: RegExp) => screen.getByRole("button", { name });
const written = () => writes().map(([command, args]) => [command, args]);

test("the sample ticket keeps its values and others show an example", async () => {
  await open();
  expect(row(/^Word count, Number/).textContent).toContain("450");
  expect(row(/^Headline, Text/).textContent).toContain("Paper you can feel");
  expect(writes()).toEqual([]);
});

test("making a Project field available across the Workspace requires confirmation and keeps the same selection", async () => {
  const answer = bridge.answer;
  bridge.answer = (command, args) => {
    if (command === "promote_project_field") {
      fields[1] = { ...fields[1]!, workspace: true };
      return fields[1];
    }
    return answer(command, args);
  };
  await open();
  await press(/^Word count, Number/);
  await press("Make Workspace field…");
  const dialog = screen.getByRole("dialog", {
    name: "Make Word count a Workspace field?",
  });
  expect(dialog.textContent).toContain("Marketing");
  expect(dialog.textContent).toContain("This change can’t be undone.");
  await press("Cancel");
  expect(writes()).toEqual([]);
  await press("Make Workspace field…");
  await press("Make Workspace field");
  await screen.findByText("Name, type and options belong to the Workspace.");
  expect(written()).toEqual([
    ["promote_project_field", { projectId: "p1", field: "w" }],
  ]);
  expect(row(/^Word count, Number/).textContent).toContain("450");
  expect(screen.queryByText("Make Workspace field…")).toBeNull();
  expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
});

test("a promotion conflict names the other Project and leaves the local field editable", async () => {
  const answer = bridge.answer;
  bridge.answer = (command, args) => {
    if (command === "promote_project_field")
      throw {
        code: "conflict",
        message: "Mori already has a field named Headline.",
      };
    return answer(command, args);
  };
  await open();
  await press(/^Headline, Text/);
  await press("Make Workspace field…");
  await press("Make Workspace field");
  await screen.findByText(/Mori already has a field named Headline/);
  await press("Cancel");
  expect(screen.getByDisplayValue("Headline")).toBeTruthy();
  expect(writes()).toHaveLength(1);
});

test("a tile adds its type under a free name and opens it", async () => {
  fields = [def("h", "Headline"), def("c", "Checkbox", { type: "checkbox" })];
  await open();
  await press(/^Checkbox\s*Yes$/);
  expect(written()).toEqual([
    [
      "add_project_field",
      {
        projectId: "p1",
        name: "Checkbox 2",
        kind: "checkbox",
        onCards: false,
      },
    ],
  ]);
});

test("Workspace Fields previews deletion with the current count and can restore the field", async () => {
  const answer = bridge.answer;
  let attempts = 0;
  bridge.answer = (command, args) => {
    if (command === "preview_workspace_field_delete")
      return { id: "w", name: "Word count", tickets: 7 };
    if (command === "delete_workspace_field") {
      const preview = { id: "w", name: "Word count", tickets: 9 };
      if (++attempts === 1) return { result: "changed", preview };
      fields = fields.filter(({ id }) => id !== "w");
      return { result: "deleted", preview };
    }
    if (command === "restore_workspace_field")
      fields = [
        ...fields,
        def("w", "Word count", { type: "number", tickets: 7 }),
      ];
    return answer(command, args);
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <FieldsStudio projects={[project, other]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await screen.findByRole("button", { name: /^Word count, Number/ });
  await press(/^Word count, Number/);
  await press("Delete field…");
  expect(await screen.findByText(/7 tickets have a value/)).toBeTruthy();
  expect(attempts).toBe(0);
  await userEvent.click(
    within(await screen.findByRole("alertdialog")).getByRole("button", {
      name: "Delete field",
    }),
  );
  expect(await screen.findByText(/9 tickets have a value/)).toBeTruthy();
  expect(attempts).toBe(1);
  expect(bridge.calls).toContainEqual([
    "delete_workspace_field",
    { field: "w", preview: { id: "w", name: "Word count", tickets: 7 } },
  ]);
  await userEvent.click(
    within(await screen.findByRole("alertdialog")).getByRole("button", {
      name: "Delete field",
    }),
  );
  expect(bridge.calls).toContainEqual([
    "delete_workspace_field",
    { field: "w", preview: { id: "w", name: "Word count", tickets: 9 } },
  ]);
  await userEvent.click(await screen.findByRole("button", { name: "Undo" }));
  await screen.findByRole("button", { name: /^Word count, Number/ });
  expect(bridge.calls).toContainEqual([
    "restore_workspace_field",
    { field: "w" },
  ]);
  expect(
    bridge.calls.some(([command]) => command === "delete_project_field"),
  ).toBe(false);
});

test("removing the Workspace Agent field keeps assignments", async () => {
  fields = [def("a", "Assigned Agent", { type: "agent", workspace: true })];
  const answer = bridge.answer;
  bridge.answer = (command, args) =>
    command === "preview_workspace_field_delete"
      ? { id: "a", name: "Assigned Agent", tickets: 3 }
      : answer(command, args);
  render(
    <TestReads>
      <StatusLineRegion>
        <FieldsStudio projects={[project]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await userEvent.click(
    await screen.findByRole("button", { name: /^Assigned Agent, Agent/ }),
  );
  await press("Delete field…");
  expect(
    await screen.findByText(
      /3 tickets have an assigned Agent.*Assignments stay/,
    ),
  ).toBeTruthy();
});

test("a Project shows the Agent only once", async () => {
  fields.push(def("a", "Agent", { type: "agent" }));
  await open();
  expect(screen.getByRole("button", { name: /Already here/ })).toHaveProperty(
    "disabled",
    true,
  );
});

test("a Project can change an inherited field’s card visibility and open its Workspace definition", async () => {
  fields = [
    def("h", "Headline", { workspace: true, on_cards: true }),
    def("local", "Local detail"),
  ];
  const signal = fakeChangeSignal();
  const answer = bridge.answer;
  bridge.answer = (command, args) => {
    if (command === "edit_project_field")
      fields = fields.map((field) =>
        field.id === args.field
          ? { ...field, on_cards: false, cards_overridden: true }
          : field,
      );
    return answer(command, args);
  };
  const openWorkspace = vi.fn();
  render(
    <TestReads signal={signal}>
      <StatusLineRegion>
        <FieldsStudio
          project={project}
          projects={[project]}
          onWorkspaceFields={openWorkspace}
        />
      </StatusLineRegion>
    </TestReads>,
  );
  const shared = await screen.findByRole("button", {
    name: /^Headline, Text, Workspace/,
  });
  await userEvent.click(shared);
  expect(screen.queryByRole("button", { name: /^Delete field/ })).toBeNull();
  expect(screen.queryByRole("textbox", { name: "Name" })).toBeNull();
  const show = screen.getByRole("switch", { name: "Show on cards" });
  expect(show.getAttribute("aria-checked")).toBe("true");
  await userEvent.click(show);
  await waitFor(() => expect(show.getAttribute("aria-checked")).toBe("false"));
  fields = fields.map((field) =>
    field.id === "h" ? { ...field, types: ["task"] } : field,
  );
  await act(async () => signal.change());
  await screen.findByRole("button", { name: "Shows on: task" });
  expect(show.getAttribute("aria-checked")).toBe("false");
  await press("Edit Workspace field");
  expect(openWorkspace).toHaveBeenCalledWith("h");
  expect(writes()).toEqual([
    ["edit_project_field", { projectId: "p1", field: "h", onCards: false }],
  ]);
});

test("Workspace option ordering uses the selected field and option IDs", async () => {
  fields = [
    def("area", "Area", {
      type: "single",
      options: [
        { id: "a", name: "Print", color: "teal" },
        { id: "b", name: "Studio", color: "purple" },
      ],
    }),
  ];
  render(
    <TestReads>
      <StatusLineRegion>
        <FieldsStudio projects={[project]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await screen.findByRole("button", { name: /^Area, Single choice/ });
  await press(/^Area, Single choice/);
  await userEvent.click(
    screen.getByRole("button", { name: "Actions for Studio" }),
  );
  await userEvent.click(
    await screen.findByRole("menuitem", { name: "Move up" }),
  );
  await waitFor(() =>
    expect(bridge.calls).toContainEqual([
      "move_workspace_field_option",
      { field: "area", option: "b", before: "a" },
    ]),
  );
});

test("a Project reorders and limits a shared field and can bring its earlier placement back", async () => {
  const local = def("local", "Local detail");
  let area = def("area", "Area", { workspace: true, on_cards: false });
  fields = [area, local];
  let excluded = false;
  const answer = bridge.answer;
  bridge.answer = (command, args) => {
    if (command === "excluded_project_fields") return excluded ? [area] : [];
    if (command === "move_project_field") fields = [local, area];
    if (command === "edit_project_field" && args.types) {
      area = { ...area, types: ["task"] };
      fields = [local, area];
    }
    if (command === "delete_project_field") {
      excluded = true;
      fields = [local];
      return { id: "area", name: "Area", tickets: 2 };
    }
    if (command === "restore_project_field") {
      excluded = false;
      fields = [local, area];
    }
    return answer(command, args);
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <FieldsStudio project={project} projects={[project]} />
      </StatusLineRegion>
    </TestReads>,
  );
  const first = await screen.findByRole("button", {
    name: /^Area, Text, Workspace, 1 of/,
  });
  await act(async () =>
    fireEvent.keyDown(first, { key: "ArrowDown", altKey: true }),
  );
  await userEvent.click(
    await screen.findByRole("button", { name: /^Area, Text, Workspace, 2 of/ }),
  );
  await userEvent.click(
    screen.getByRole("button", { name: "Shows on: All tickets" }),
  );
  await userEvent.click(
    await screen.findByRole("menuitemcheckbox", { name: "task" }),
  );
  await userEvent.keyboard("{Escape}");
  await userEvent.click(
    await screen.findByRole("button", { name: "Leave out of Marketing" }),
  );
  expect(await screen.findByText("Left out")).toBeTruthy();
  await userEvent.click(
    screen.getByRole("button", { name: "Bring back Area" }),
  );
  await screen.findByRole("button", {
    name: /^Area, Text, Workspace, only on task, 2 of/,
  });
  expect(writes()).toEqual([
    ["move_project_field", { projectId: "p1", field: "area", after: "local" }],
    ["edit_project_field", { projectId: "p1", field: "area", types: ["task"] }],
    ["delete_project_field", { projectId: "p1", field: "area" }],
    ["restore_project_field", { projectId: "p1", field: "area" }],
  ]);
});

test("Alt and an arrow move a row and the Board button shows it on cards", async () => {
  await open();
  await act(async () => {
    fireEvent.keyDown(row(/^Word count, Number/), {
      key: "ArrowUp",
      altKey: true,
    });
  });
  await press("Show Headline on cards");
  expect(written()).toEqual([
    ["move_project_field", { projectId: "p1", field: "w", before: "h" }],
    ["edit_project_field", { projectId: "p1", field: "h", onCards: true }],
  ]);
});

test("Shows on starts at All tickets and lists the ticket types", async () => {
  fields = [def("h", "Headline", { types: ["bug"], kept: 3, tickets: 4 })];
  await open();
  await press(/^Headline, Text, only on bug/);
  screen.getByText("3 other tickets have a value and keep it.");
  await act(async () => {
    fireEvent.pointerDown(
      screen.getByRole("button", { name: "Shows on: bug" }),
      {
        button: 0,
      },
    );
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("menuitemcheckbox", { name: "bug" }));
  });
  expect(written()).toEqual([
    ["edit_project_field", { projectId: "p1", field: "h", types: [] }],
  ]);
});

test("Fields shows and edits the same stable ticket type placement as Ticket types", async () => {
  const bug = {
    id: "236c297b-7059-48f6-b4de-2f35a01b4719",
    name: "Incident",
    color: "red" as const,
    icon: "bug",
    about: "",
    description: "",
    instructions: "",
    agent_id: null,
    workflow_id: null,
  };
  ticketTypes = [bug];
  // Its tag stays in the vocabulary, marked as converted: it is not a second choice.
  typeTags = ["incident", "task"];
  fields = [def("h", "Headline", { types: [bug.id, "task"] })];

  await open();
  await press(/^Headline, Text, only on Incident, task/);
  await userEvent.click(
    screen.getByRole("button", { name: "Shows on: Incident, task" }),
  );
  const incident = await screen.findByRole("menuitemcheckbox", {
    name: "Incident",
  });
  expect(incident.getAttribute("aria-checked")).toBe("true");
  expect(
    screen.queryByRole("menuitemcheckbox", { name: "incident" }),
  ).toBeNull();
  await userEvent.click(incident);
  expect(written()).toEqual([
    ["edit_project_field", { projectId: "p1", field: "h", types: ["task"] }],
  ]);
});

test("the type picker previews fields while keeping the sample ticket's values", async () => {
  const incident: TicketType = {
    id: "236c297b-7059-48f6-b4de-2f35a01b4719",
    name: "Incident",
    color: "red",
    icon: "bug",
    about: "",
    description: "",
    instructions: "",
    agent_id: null,
    workflow_id: null,
  };
  typeTags = [];
  groups = [];
  ticketTypes = [incident];
  fields = [
    def("h", "Headline", { types: [incident.id] }),
    def("w", "Word count", { type: "number", types: [incident.id] }),
  ];
  await open();

  const preview = screen.getByRole("region", { name: /On the ticket/ });
  expect(within(preview).getByText("No type")).toBeTruthy();
  expect(screen.getByText(/Type is available on every ticket/)).toBeTruthy();
  expect(screen.getByText("Show the fields on")).toBeTruthy();
  expect(row(/^Headline, Text/).textContent).toContain("Not on this ticket");
  expect(row(/^Word count, Number/).textContent).toContain("450");

  await press(/^Word count, Number/);
  expect(screen.getByText("T-KQ1 has a value and keeps it.")).toBeTruthy();
  await userEvent.click(
    screen.getByRole("button", { name: "Show the fields on: No type" }),
  );
  await userEvent.click(
    await screen.findByRole("option", { name: "Incident" }),
  );
  expect(
    screen.getByRole("button", { name: "Show the fields on: Incident" }),
  ).toBeTruthy();
  expect(row(/^Headline, Text/).textContent).toContain("Paper you can feel");
  expect(row(/^Word count, Number/).textContent).toContain("450");
  expect(writes()).toEqual([]);
});

test("Shows on is left out when there are no ticket types", async () => {
  typeTags = [];
  await open();
  await press(/^Headline, Text/);
  screen.getByRole("switch", { name: "Show on cards" });
  expect(screen.queryByText("Shows on")).toBeNull();
});

test("deleting a used field says how many tickets have a value, and Undo restores it", async () => {
  await open();
  await press(/^Word count, Number/);
  await press("Delete field…");
  screen.getByText(
    "5 tickets have a value. Undo brings the field and its values back.",
  );
  await press("Delete field");
  expect(written()).toEqual([
    ["delete_project_field", { projectId: "p1", field: "w" }],
  ]);
  await press("Undo");
  await waitFor(() =>
    expect(written().at(-1)).toEqual([
      "restore_project_field",
      { projectId: "p1", field: "w" },
    ]),
  );
});

test("options save as they change, and a removed one can come back", async () => {
  fields = [
    def("h", "Headline"),
    def("s", "Channel", {
      type: "single",
      options: [{ id: "o1", name: "Blog", color: "teal" }],
    }),
  ];
  bridge.answer = ((answer) => (command: string, args: object) =>
    command === "delete_field_option"
      ? { id: "o1", name: "Blog", tickets: 2 }
      : answer(command, args as Record<string, unknown>))(bridge.answer);
  await open();
  await press(/^Channel, Single choice/);
  const name = screen.getByRole("textbox", { name: "Option 1" });
  await act(async () => {
    fireEvent.change(name, { target: { value: "Journal" } });
    fireEvent.blur(name);
  });
  await press("Add option");
  const added = screen.getByRole("textbox", { name: "Option 2" });
  await act(async () => {
    fireEvent.change(added, { target: { value: "Video" } });
    fireEvent.keyDown(added, { key: "Enter" });
  });
  await press("Remove Blog");
  await press("Undo");
  await waitFor(() =>
    expect(written().map(([command]) => command)).toEqual([
      "edit_field_option",
      "add_field_option",
      "delete_field_option",
      "restore_field_option",
    ]),
  );
  expect(written()[0]![1]).toMatchObject({ option: "o1", name: "Journal" });
  expect(written()[1]![1]).toMatchObject({ field: "s", name: "Video" });
});

test("a choice field of another Project is reused, and says who shares it", async () => {
  await open();
  await press(/^Channel\s*Mori$/);
  expect(written()).toEqual([
    ["add_existing_project_field", { projectId: "p1", field: "c" }],
  ]);
});

test("Used in names the Projects that share a field's options", async () => {
  fields = [def("h", "Headline"), def("c", "Channel", { type: "single" })];
  await open();
  await press(/^Channel, Single choice/);
  within(screen.getByRole("complementary", { name: "Channel" })).getByText(
    "Shared with Mori. Changes to its options apply there too.",
  );
});

test("the foot names the tag groups the Workspace has for tickets", async () => {
  groups = [
    { id: "g", name: "Area" },
    { id: "h", name: "Size" },
    { id: "i", name: "Channel", scope: ["files"] },
  ];
  await open();
  screen.getByText(
    "Drag a field to move it. Area and Size are in every Project.",
  );
});

test("dragging a row onto the card shows it on cards", async () => {
  await open();
  const rect = (top: number, left: number, width: number, height: number) =>
    ({
      top,
      left,
      width,
      height,
      bottom: top + height,
      right: left + width,
    }) as DOMRect;
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(
    function (this: Element) {
      if (this.matches(".wf-board")) return rect(0, 500, 200, 200);
      if (this.matches(".wf-paper")) return rect(0, 0, 300, 300);
      return rect(0, 0, 300, 36);
    },
  );
  const drag = async (to: { clientX: number; clientY: number }) => {
    await act(async () => {
      fireEvent.pointerDown(row(/^Headline, Text/), {
        button: 0,
        clientX: 10,
        clientY: 10,
      });
      fireEvent.pointerMove(window, to);
    });
  };
  await drag({ clientX: 560, clientY: 60 });
  await act(async () => {
    fireEvent.keyDown(window, { key: "Escape" });
  });
  expect(writes()).toEqual([]);
  await drag({ clientX: 560, clientY: 60 });
  await act(async () => {
    fireEvent.pointerUp(window);
    await new Promise((resolve) => setTimeout(resolve, 250));
  });
  expect(written()).toEqual([
    ["edit_project_field", { projectId: "p1", field: "h", onCards: true }],
  ]);
  vi.restoreAllMocks();
});

test("closing a panel by keyboard puts the focus back on the field's row", async () => {
  await open();
  const headline = row(/^Headline, Text/);
  headline.focus();
  // A button's Enter arrives as a click.
  await act(async () => {
    fireEvent.click(headline);
  });
  await act(async () => {
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  });
  expect(document.activeElement).toBe(headline);
});
