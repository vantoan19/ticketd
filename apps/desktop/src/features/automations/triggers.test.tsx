// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { WorkflowSetup } from "@/lib/api/ticket-types";
import type { ProjectStatusColumn } from "@/lib/api/client";
import { invoke } from "@tauri-apps/api/core";
import { beaconWireSource, githubWireSource } from "@/test/source-fixtures";
import { EditorUnderTest } from "@/features/automations/testing";
import type {
  Automation,
  AutomationDefinition,
} from "@/features/automations/client";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
Element.prototype.scrollIntoView = () => {};
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
window.DOMMatrixReadOnly = class {
  m22 = 1;
} as unknown as typeof DOMMatrixReadOnly;

const PROJECTS = ["web-app", "api"].map((name) => ({
  id: `project-${name}`,
  name,
  path: `C:\\code\\${name}`,
  paths: [`C:\\code\\${name}`],
}));
beforeEach(() => {
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "list_projects") return PROJECTS;
    if (command === "list_sources")
      return [githubWireSource, { ...beaconWireSource, saved: null }];
    throw new Error(`unexpected command ${command}`);
  });
});
afterEach(cleanup);

const nothing = () => {};
/** The definition as last saved. */
let saved: AutomationDefinition | undefined;
const open = async (
  patch: Partial<Automation> = {},
  workspaceStatuses?: ProjectStatusColumn[],
  workflow?: WorkflowSetup,
) => {
  saved = undefined;
  render(
    <EditorUnderTest
      workflow={workflow}
      automation={{
        id: "automation-1",
        name: "Triage",
        trigger: null,
        conditions: [],
        steps: [],
        enabled: false,
        arrived_off: false,
        problems: [],
        has_ticket: true,
        ...patch,
      }}
      {...(workspaceStatuses && { workspaceStatuses })}
      agents={[]}
      expanded={false}
      single={false}
      onExpand={nothing}
      onReturn={nothing}
      onClose={nothing}
      onSaved={(definition) => (saved = definition)}
      onSetEnabled={nothing}
      onStopAndTurnOff={nothing}
      onDelete={nothing}
      onDuplicate={nothing}
      onCreateAgent={vi.fn()}
      onSaveAgent={() => new Promise(() => {})}
      onDeleteAgent={nothing}
      onFail={nothing}
      onRead={nothing}
      openRun={null}
      onOpenRun={nothing}
    />,
  );
  return screen.findByRole("application", { name: "Steps" });
};
/** Opens the menu a button carries and chooses an item from it. */
const choose = async (button: HTMLElement, item: string) => {
  fireEvent.keyDown(button, { key: "Enter" });
  const menu = await screen.findByRole("menu");
  // Plain items and ticked ones alike.
  const found = [
    ...menu.querySelectorAll<HTMLElement>('[role^="menuitem"]'),
  ].find((element) => element.textContent.startsWith(item));
  if (!found) throw new Error(`the menu has no ${item}`);
  fireEvent.click(found);
  // A menu of several choices stays open for the next one.
  if (menu.isConnected) fireEvent.keyDown(menu, { key: "Escape" });
};
const triggerCard = (steps: HTMLElement) =>
  within(steps).getByRole("button", { name: /^(Trigger|When)/ });
/** Chooses what starts it and answers with the panel that opens. */
const start = async (steps: HTMLElement, item: string, panel: string) => {
  // A card with a trigger carries the menu on its own button.
  const menu = within(steps).queryByRole("button", {
    name: "Change what starts it",
  });
  await choose(menu ?? triggerCard(steps), item);
  return screen.findByRole("complementary", { name: panel });
};
const TAGGED = {
  trigger: { kind: "tag_added" as const, tag: "ready-for-triage" },
};
const openPanel = async (patch: Partial<Automation>) => {
  const steps = await open(patch);
  fireEvent.click(triggerCard(steps));
  return { steps, panel: await screen.findByRole("complementary") };
};

test("the trigger menu offers the six ticket triggers under A ticket changes", async () => {
  const steps = await open();
  fireEvent.keyDown(triggerCard(steps), { key: "Enter" });
  const menu = await screen.findByRole("menu");

  expect(within(menu).getByText("A ticket changes")).toBeTruthy();
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .slice(0, 6)
      .map(
        (item) =>
          item.querySelector(".flow-menu-item-text")?.firstChild?.nodeValue,
      ),
  ).toEqual([
    "Ticket created",
    "Ticket updated",
    "Status changed",
    "Tag added",
    "Tag removed",
    "Update posted",
  ]);
});

test("a trigger that needs nothing more is saved as chosen, and its panel holds only conditions", async () => {
  const steps = await open();

  for (const [item, kind, title] of [
    ["Ticket created", "ticket_created", "When a ticket is created"],
    ["Ticket updated", "ticket_updated", "When a ticket is updated"],
    ["Update posted", "activity_created", "When an update is posted"],
  ] as const) {
    const panel = await start(steps, item, title);
    expect(saved?.trigger).toEqual({ kind });
    expect(triggerCard(steps).getAttribute("aria-label")).toBe(
      `Trigger: ${title}`,
    );
    expect(within(panel).queryByRole("textbox")).toBeNull();
    expect(
      within(panel).getByRole("button", { name: "Add condition" }),
    ).toBeTruthy();
  }
});

test("Tag removed names a tag, as Tag added does", async () => {
  const steps = await open();
  const panel = await start(steps, "Tag removed", "When a tag is removed");

  fireEvent.change(within(panel).getByRole("textbox", { name: "Tag" }), {
    target: { value: "Blocked" },
  });

  expect(saved?.trigger).toEqual({ kind: "tag_removed", tag: "blocked" });
  expect(triggerCard(steps).getAttribute("aria-label")).toBe(
    "When a tag is removed: blocked",
  );
});

test("Status changed takes a To status and an optional From status", async () => {
  const steps = await open();
  const panel = await start(steps, "Status changed", "When the status changes");
  expect(saved?.trigger).toEqual({
    kind: "status_changed",
    to: null,
    from: null,
  });
  expect(triggerCard(steps).getAttribute("aria-label")).toBe(
    "When the status changes: Choose a status",
  );

  await choose(
    within(panel).getByRole("button", { name: "To: choose a status" }),
    "In review",
  );
  expect(saved?.trigger).toEqual({
    kind: "status_changed",
    to: "In review",
    from: null,
  });
  expect(triggerCard(steps).getAttribute("aria-label")).toBe(
    "When the status changes: To In review",
  );

  await choose(
    within(panel).getByRole("button", { name: "From: Any status" }),
    "In progress",
  );
  expect(saved?.trigger).toEqual({
    kind: "status_changed",
    to: "In review",
    from: "In progress",
  });
  expect(triggerCard(steps).getAttribute("aria-label")).toBe(
    "When the status changes: From In progress to In review",
  );

  await choose(
    within(panel).getByRole("button", { name: "From: In progress" }),
    "Any status",
  );
  expect(saved?.trigger).toMatchObject({ from: null });
});

test("conditions on project, source and tags are rows in the trigger's panel and a line on its card", async () => {
  const { steps, panel } = await openPanel(TAGGED);
  const add = (item: string) =>
    choose(within(panel).getByRole("button", { name: "Add condition" }), item);
  expect(within(panel).queryByText("All conditions must match.")).toBeNull();

  await add("Project");
  expect(saved?.conditions).toEqual([{ kind: "project", any_of: [] }]);
  await choose(
    within(panel).getByRole("button", { name: "Project is" }),
    "web-app",
  );
  await choose(
    within(panel).getByRole("button", { name: "Project is: web-app" }),
    "api",
  );

  await add("Source");
  await choose(
    within(panel).getByRole("button", { name: "Source is" }),
    "GitHub",
  );

  await add("Tags");
  fireEvent.change(
    within(panel).getByRole("textbox", { name: "Condition tag" }),
    { target: { value: "WontFix" } },
  );
  await choose(
    within(panel).getByRole("button", { name: "Tag: has" }),
    "does not have",
  );

  expect(saved?.conditions).toEqual([
    { kind: "project", any_of: ["project-web-app", "project-api"] },
    { kind: "source", any_of: ["github"] },
    { kind: "tag", tag: "wontfix", has: false },
  ]);
  expect(within(panel).getByText("All conditions must match.")).toBeTruthy();
  // A line on the trigger's card, not a card of their own.
  expect(triggerCard(steps).textContent).toContain(
    "Only in web-app or api, from GitHub, without wontfix",
  );
  expect(within(steps).getAllByRole("button", { name: /^When/ })).toHaveLength(
    1,
  );
});

test("a ticket has one project and one source, so each is offered as a condition once; tags are offered again", async () => {
  const { panel } = await openPanel({
    ...TAGGED,
    conditions: [
      { kind: "project", any_of: ["project-api"] },
      { kind: "source", any_of: ["local"] },
      { kind: "tag", tag: "bug", has: true },
    ],
  });

  fireEvent.keyDown(
    within(panel).getByRole("button", { name: "Add condition" }),
    { key: "Enter" },
  );
  const menu = await screen.findByRole("menu", { name: "Add condition" });
  const disabled = (name: RegExp) =>
    within(menu).getByRole("menuitem", { name }).getAttribute("aria-disabled");
  expect([
    disabled(/^Project/),
    disabled(/^Source/),
    disabled(/^Tags/),
  ]).toEqual(["true", "true", null]);
});

test("a condition is removed from its row", async () => {
  const { steps, panel } = await openPanel({
    ...TAGGED,
    conditions: [
      { kind: "project", any_of: ["project-api"] },
      { kind: "source", any_of: ["local"] },
      { kind: "tag", tag: "bug", has: true },
    ],
  });
  // The project's name arrives with the list of projects.
  await waitFor(() =>
    expect(triggerCard(steps).textContent).toContain(
      "Only in api, local tickets, with bug",
    ),
  );

  fireEvent.click(
    within(panel).getByRole("button", {
      name: "Remove condition: Source is Local",
    }),
  );

  expect(saved?.conditions).toEqual([
    { kind: "project", any_of: ["project-api"] },
    { kind: "tag", tag: "bug", has: true },
  ]);
  expect(triggerCard(steps).textContent).toContain("Only in api, with bug");
});

test("an Automation offers registered sources before connection setup", async () => {
  const { panel } = await openPanel({
    ...TAGGED,
    conditions: [{ kind: "source", any_of: [] }],
  });
  await choose(
    within(panel).getByRole("button", { name: "Source is" }),
    "Beacon Tracker",
  );
  expect(saved?.conditions).toEqual([{ kind: "source", any_of: ["beacon"] }]);
  expect(
    within(panel).getByRole("button", { name: "Source is: Beacon Tracker" }),
  ).toBeTruthy();
});

test("a source condition names more than one source", async () => {
  const { panel } = await openPanel({
    ...TAGGED,
    conditions: [{ kind: "source", any_of: ["github"] }],
  });

  await choose(
    within(panel).getByRole("button", { name: "Source is: GitHub" }),
    "Local",
  );
  expect(saved?.conditions).toEqual([
    { kind: "source", any_of: ["github", "local"] },
  ]);

  // The menu stays open between picks: one condition names several.
  fireEvent.keyDown(
    within(panel).getByRole("button", { name: "Source is: GitHub or Local" }),
    { key: "Enter" },
  );
  const menu = await screen.findByRole("menu");
  fireEvent.click(
    within(menu).getByRole("menuitemcheckbox", { name: "Local" }),
  );
  fireEvent.click(
    within(menu).getByRole("menuitemcheckbox", { name: "Local" }),
  );
  expect(menu.isConnected).toBe(true);
  expect(saved?.conditions).toEqual([
    { kind: "source", any_of: ["github", "local"] },
  ]);
  fireEvent.keyDown(menu, { key: "Escape" });

  // Unticking one leaves the other.
  await choose(
    within(panel).getByRole("button", { name: "Source is: GitHub or Local" }),
    "GitHub",
  );
  expect(saved?.conditions).toEqual([{ kind: "source", any_of: ["local"] }]);
});

test("trigger status and Add condition menus give every item a leading icon and put Any status last after a hairline", async () => {
  const { panel } = await openPanel({
    ...TAGGED,
    trigger: { kind: "status_changed", to: "In review", from: null },
  });

  fireEvent.keyDown(
    within(panel).getByRole("button", { name: "From: Any status" }),
    { key: "Enter" },
  );
  const fromMenu = await screen.findByRole("menu", { name: /^From/ });
  const fromItems = within(fromMenu).getAllByRole("menuitemradio");
  expect(fromItems.at(-1)?.textContent).toBe("Any status");
  expect(within(fromMenu).getAllByRole("separator")).toHaveLength(1);
  for (const item of fromItems) {
    expect(item.querySelector("svg[aria-hidden='true']")).not.toBeNull();
  }
  fireEvent.keyDown(fromMenu, { key: "Escape" });

  fireEvent.keyDown(
    within(panel).getByRole("button", { name: "Add condition" }),
    { key: "Enter" },
  );
  const condMenu = await screen.findByRole("menu", { name: "Add condition" });
  for (const item of within(condMenu).getAllByRole("menuitem")) {
    expect(item.querySelector("svg[aria-hidden='true']")).not.toBeNull();
  }
});

const WITH_STATUSES = {
  ...PROJECTS[0]!,
  statuses: ["Drafting", "Editing"].map((name) => ({
    id: `status-${name}`,
    name,
    kind: "In progress" as const,
    color: "purple" as const,
    default: false,
  })),
};
const listStatuses = () =>
  vi
    .mocked(invoke)
    .mockImplementation(async (command) =>
      command === "list_projects" ? [WITH_STATUSES] : [],
    );

test("To and From take a Project's status by ID, and a kind drops the ID", async () => {
  listStatuses();
  const steps = await open();
  const panel = await start(steps, "Status changed", "When the status changes");

  await choose(
    within(panel).getByRole("button", { name: "To: choose a status" }),
    "Editing",
  );
  await choose(
    within(panel).getByRole("button", { name: "From: Any status" }),
    "Drafting",
  );
  expect(saved?.trigger).toEqual({
    kind: "status_changed",
    to: "In progress",
    from: "In progress",
    to_project_status: "status-Editing",
    from_project_status: "status-Drafting",
  });
  expect(triggerCard(steps).getAttribute("aria-label")).toBe(
    "When the status changes: From Drafting to Editing",
  );

  await choose(
    within(panel).getByRole("button", { name: "From: Drafting" }),
    "Any status",
  );
  await choose(
    within(panel).getByRole("button", { name: "To: Editing" }),
    "Done",
  );
  expect(saved?.trigger).toEqual({
    kind: "status_changed",
    to: "Done",
    from: null,
  });
});

test("a check and a change name a Project's status, and a deleted one is said in its place", async () => {
  listStatuses();
  const { steps } = await openPanel({
    ...TAGGED,
    steps: [
      {
        id: "check",
        kind: "if",
        checks: [
          {
            kind: "status",
            status: "In progress",
            project_status: "status-Gone",
            is: true,
          },
        ],
        yes: [
          {
            id: "move",
            kind: "change_ticket",
            change: {
              action: "set_status",
              status: "In progress",
              project_status: "status-Editing",
            },
          },
        ],
        no: [],
      },
    ],
  });
  await within(steps).findByRole("button", {
    name: /^Change ticket: Set status to Editing/,
  });
  fireEvent.click(within(steps).getByRole("button", { name: /^If: / }));
  const panel = await screen.findByRole("complementary", { name: "If" });

  await choose(
    within(panel).getByRole("button", { name: "Status is: a deleted status" }),
    "Drafting",
  );
  expect(saved?.steps[0]).toMatchObject({
    checks: [
      {
        kind: "status",
        status: "In progress",
        project_status: "status-Drafting",
        is: true,
      },
    ],
  });
});

test("Agent assigned is a trigger with nothing more to choose", async () => {
  const steps = await open();
  await start(steps, "Agent assigned", "When an Agent is assigned");

  expect(saved?.trigger).toEqual({ kind: "agent_assigned" });
  expect(triggerCard(steps).getAttribute("aria-label")).toBe(
    "Trigger: When an Agent is assigned",
  );
});
test("Workspace statuses appear once beside private statuses and save exact IDs across the editor", async () => {
  const workspaceStatuses = WITH_STATUSES.statuses.map((status) => ({
    ...status,
    id: `shared-${status.id}`,
  }));
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "list_projects"
      ? [
          WITH_STATUSES,
          {
            ...PROJECTS[1],
            status_source: "workspace",
            statuses: workspaceStatuses,
          },
        ]
      : [],
  );
  const steps = await open(
    {
      ...TAGGED,
      steps: [
        {
          id: "if",
          kind: "if",
          checks: [{ kind: "status", status: "Done", is: true }],
          yes: [
            {
              id: "move",
              kind: "change_ticket",
              change: { action: "set_status", status: "Done" },
            },
          ],
          no: [],
        },
      ],
    },
    workspaceStatuses,
  );

  const panel = await start(steps, "Status changed", "When the status changes");
  fireEvent.keyDown(
    within(panel).getByRole("button", { name: "To: choose a status" }),
    { key: "Enter" },
  );
  const menu = await screen.findByRole("menu");
  const shared = within(menu).getByRole("group", {
    name: "Workspace statuses",
  });
  const local = within(menu).getByRole("group", { name: "Project statuses" });
  expect(within(shared).getAllByRole("menuitemradio")).toHaveLength(2);
  expect(within(local).getAllByRole("menuitemradio")).toHaveLength(2);
  fireEvent.click(
    within(shared).getByRole("menuitemradio", { name: "Editing" }),
  );
  expect(saved?.trigger).toMatchObject({
    to: "In progress",
    to_project_status: "shared-status-Editing",
  });
  expect(triggerCard(steps).getAttribute("aria-label")).toBe(
    "When the status changes: To Editing",
  );

  fireEvent.click(within(steps).getByRole("button", { name: /^If: / }));
  const checkPanel = await screen.findByRole("complementary", { name: "If" });
  fireEvent.keyDown(
    within(checkPanel).getByRole("button", { name: "Status is: Done" }),
    { key: "Enter" },
  );
  const checkMenu = await screen.findByRole("menu");
  fireEvent.click(
    within(
      within(checkMenu).getByRole("group", { name: "Workspace statuses" }),
    ).getByRole("menuitem", { name: "Drafting" }),
  );
  expect(saved?.steps[0]).toMatchObject({
    checks: [
      {
        kind: "status",
        status: "In progress",
        project_status: "shared-status-Drafting",
        is: true,
      },
    ],
  });

  fireEvent.click(
    within(steps).getByRole("button", { name: /^Change ticket: / }),
  );
  const actionPanel = await screen.findByRole("complementary", {
    name: "Change ticket",
  });
  fireEvent.keyDown(
    within(actionPanel).getByRole("combobox", { name: "Status: Done" }),
    { key: "Enter" },
  );
  const options = await screen.findByRole("listbox");
  fireEvent.click(
    within(
      within(options).getByRole("group", { name: "Workspace statuses" }),
    ).getByRole("option", { name: "Editing" }),
  );
  expect(saved?.steps[0]).toMatchObject({
    yes: [
      {
        change: {
          action: "set_status",
          status: "In progress",
          project_status: "shared-status-Editing",
        },
      },
    ],
  });
  expect(
    within(steps).getByRole("button", {
      name: /^Change ticket: Set status to Editing/,
    }),
  ).toBeTruthy();
});

test("a dormant private status keeps its Automation label and stays out of choices", async () => {
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "list_projects"
      ? [
          {
            ...PROJECTS[0],
            status_source: "workspace",
            retained_status_names: { "status-private": "Private review" },
          },
        ]
      : [],
  );
  const steps = await open({
    trigger: {
      kind: "status_changed",
      to: "In review",
      from: null,
      to_project_status: "status-private",
    },
    steps: [
      {
        id: "move",
        kind: "change_ticket",
        change: {
          action: "set_status",
          status: "In review",
          project_status: "status-private",
        },
      },
    ],
  });
  expect(triggerCard(steps).getAttribute("aria-label")).toBe(
    "When the status changes: To Private review",
  );
  fireEvent.click(triggerCard(steps));
  const triggerPanel = await screen.findByRole("complementary", {
    name: "When the status changes",
  });
  fireEvent.keyDown(
    within(triggerPanel).getByRole("button", { name: "To: Private review" }),
    { key: "Enter" },
  );
  const menu = screen.getByRole("menu");
  expect(
    within(menu).queryByRole("menuitemradio", { name: "Private review" }),
  ).toBeNull();
  fireEvent.keyDown(menu, { key: "Escape" });

  fireEvent.click(
    within(steps).getByRole("button", {
      name: /^Change ticket: Set status to Private review/,
    }),
  );
  const action = await screen.findByRole("complementary", {
    name: "Change ticket",
  });
  fireEvent.keyDown(
    within(action).getByRole("combobox", { name: "Status: Private review" }),
    { key: "Enter" },
  );
  const list = screen.getByRole("listbox");
  expect(
    within(list).queryByRole("option", { name: "Private review" }),
  ).toBeNull();
  expect(within(list).getByRole("option", { name: "In review" })).toBeTruthy();
  expect(saved).toBeUndefined();
});

test("type trigger and condition save the live type ID and show its name on the card", async () => {
  const steps = await open({}, undefined, {
    follows: [],
    workflows: [],
    ticket_types: [
      {
        id: "fix",
        name: "Bug",
        color: "red",
        icon: "Bug",
        about: "",
        description: "",
        instructions: "",
        agent_id: null,
        workflow_id: null,
      },
    ],
  });
  const panel = await start(
    steps,
    "Ticket type changed",
    "When the ticket type changes",
  );
  expect(saved?.trigger).toEqual({ kind: "ticket_type_changed", to: null });
  await choose(
    within(panel).getByRole("button", { name: "To: Choose a ticket type" }),
    "Bug",
  );
  await choose(
    within(panel).getByRole("button", { name: "Add condition" }),
    "Ticket type",
  );
  await choose(
    within(panel).getByRole("button", { name: "Ticket type is" }),
    "Bug",
  );
  expect(saved?.trigger).toEqual({ kind: "ticket_type_changed", to: "fix" });
  expect(saved?.conditions).toEqual([{ kind: "ticket_type", any_of: ["fix"] }]);
  expect(within(steps).getByText("Only tickets of type Bug")).toBeTruthy();
});

test("an Automation card names the deleted status it referenced", async () => {
  const steps = await open({
    trigger: {
      kind: "status_changed",
      to: "In review",
      from: null,
      to_project_status: "ready",
    },
    deleted_statuses: { ready: "Ready to try" },
    steps: [
      {
        id: "move",
        kind: "change_ticket",
        change: {
          action: "set_status",
          status: "In review",
          project_status: "ready",
        },
      },
      {
        id: "check",
        kind: "if",
        checks: [
          {
            kind: "status",
            status: "In review",
            project_status: "ready",
            is: true,
          },
        ],
        yes: [],
        no: [],
      },
    ],
  });
  expect(within(steps).getAllByText("Ready to try, deleted")).toHaveLength(3);
});
