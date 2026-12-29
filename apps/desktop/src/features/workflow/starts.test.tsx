// @vitest-environment jsdom
/** What starts at a status, on the workflow page. */
import {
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
import { AutomationNavigation } from "@/features/automations/navigation";
import type { Project } from "@/lib/api/client";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ColumnStarts } from "./Starts";
import { WorkflowNavigation } from "./navigation";
import { StatusFlow } from "./StatusFlow";
import { WorkflowPage } from "./WorkflowPage";

type Args = Record<string, unknown>;
const bridge = vi.hoisted(() => ({
  calls: [] as [string, Record<string, unknown>][],
  answer: (() => undefined) as (
    command: string,
    args: Record<string, unknown>,
  ) => unknown,
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: Args) => {
    if (command === "workspace_change_token") return 1;
    if (command === "find_ticket_rows") return { rows: [], next_offset: null };
    bridge.calls.push([command, args]);
    return bridge.answer(command, args);
  },
}));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

const status = (name: string, kind: string, tickets = 0) => ({
  id: name.toLowerCase(),
  name,
  kind,
  color: "neutral",
  default: true,
  tickets,
});
const statuses = {
  own: true,
  statuses: [
    status("Idea", "Todo"),
    status("Drafting", "In progress"),
    status("Scheduled", "In progress", 3),
    status("Published", "Done"),
  ],
};
const agents = [
  {
    id: "folio",
    name: "Folio",
    handle: "folio",
    handle_ambiguous: false,
    avatar: "owl",
    description: "",
    instructions: "",
    preferences: "",
    runs_with: { harness: "claude", model: null },
    advisers: [],
  },
];
/** An Automation as the core answers it. */
const automation = (
  id: string,
  trigger: Args,
  more: Args = {},
): Record<string, unknown> => ({
  id,
  name: id,
  trigger: { kind: "status_changed", from: null, ...trigger },
  conditions: [],
  steps: [
    { id: "s", kind: "run_agent", agent_id: "folio", execution_folder: "/x" },
  ],
  enabled: true,
  arrived_off: false,
  problems: [],
  has_ticket: true,
  ...more,
});
const notify = [
  { id: "n", kind: "notify", text: "Look", opens: "ticket" as const },
];
const at = (name: string) => ({
  to: "In progress",
  to_project_status: name.toLowerCase(),
});

let automations: Record<string, unknown>[];
let shown: typeof statuses;
let other: (command: string, args: Args) => unknown;
beforeEach(() => {
  automations = [];
  shown = statuses;
  bridge.calls = [];
  other = () => undefined;
  bridge.answer = (command, args) =>
    command === "project_statuses"
      ? shown
      : command === "automation_list"
        ? automations
        : command === "agent_list"
          ? agents
          : other(command, args);
});
afterEach(cleanup);

const project: Project = { id: "p1", name: "Marketing", path: "", paths: [] };
const openAutomation = vi.fn();
function open(of: Project = project) {
  render(
    <TestReads signal={fakeChangeSignal()}>
      <StatusLineRegion>
        <AutomationNavigation value={openAutomation}>
          <WorkflowPage
            projects={[of]}
            known
            projectId={of.id}
            onTickets={() => {}}
          />
        </AutomationNavigation>
      </StatusLineRegion>
    </TestReads>,
  );
}
const chips = () =>
  screen
    .queryAllByRole("button", { name: /^When a ticket gets here: / })
    .map((chip) => chip.getAttribute("aria-label"));
/** The chips under one status. */
const under = (name: string) =>
  within(
    screen
      .getByRole("button", { name: new RegExp(`^${name}, `) })
      .closest("li")!,
  )
    .queryAllByRole("button", { name: /^When a ticket gets here: / })
    .map((chip) => chip.textContent);

test("each status carries the Automations that start there, and only those", async () => {
  automations = [
    automation("Elsewhere", at("Drafting"), {
      conditions: [{ kind: "project", any_of: ["other"] }],
    }),
    automation("Any progress", { to: "In progress" }, { steps: notify }),
    automation("Draft it", at("Drafting"), { enabled: false }),
    automation("Left it", {
      to: "Done",
      from: "In progress",
      from_project_status: "drafting",
    }),
    automation("Unfinished", at("Scheduled"), {
      enabled: false,
      problems: [{ step_id: "s", message: "Needs a folder" }],
    }),
  ];
  open();
  await screen.findByRole("button", { name: /Draft it/ });

  expect(under("Idea")).toEqual([]);
  // A trigger that names the kind starts at each status of the kind.
  expect(under("Drafting")).toEqual(["Run FolioOff", "Notify me"]);
  expect(under("Scheduled")).toEqual(["Run Folio", "Notify me"]);
  expect(under("Published")).toEqual(["Run Folio"]);
  expect(chips()).toContain("When a ticket gets here: Unfinished, needs setup");
  fireEvent.click(screen.getByRole("button", { name: /Draft it, off/ }));
  expect(openAutomation).toHaveBeenCalledWith("Draft it");
});

test("⚡ makes an Automation that is off, with its trigger filled in, and says Finish setup", async () => {
  let made: Record<string, unknown> | undefined;
  other = (command, args) => {
    const empty = {
      ...automation("new", {}, { enabled: false, steps: [] }),
      trigger: null,
    };
    if (command === "automation_create") return empty;
    if (command === "automation_update") {
      made = {
        ...empty,
        ...(args.definition as Args),
        problems: [{ step_id: "s", message: "Needs a folder" }],
      };
      automations = [made];
      return made;
    }
    return undefined;
  };
  open();
  const user = userEvent.setup();
  await user.click(
    await screen.findByRole("button", {
      name: "Choose what happens when a ticket gets to Drafting",
    }),
  );
  const menu = await screen.findByRole("menu", {
    name: "When a ticket gets to Drafting",
  });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["Run Folio", "Notify me", "Change ticket"]);
  await user.click(within(menu).getByRole("menuitem", { name: "Run Folio" }));

  await screen.findByText("Finish setup");
  expect(made).toMatchObject({
    name: "Run Folio",
    trigger: {
      kind: "status_changed",
      to: "In progress",
      from: null,
      to_project_status: "drafting",
    },
    conditions: [],
    steps: [{ kind: "run_agent", agent_id: "folio", execution_folder: null }],
  });
  expect(bridge.calls.map(([command]) => command)).not.toContain(
    "automation_set_enabled",
  );
  expect(openAutomation).not.toHaveBeenCalledWith("new");
  expect(
    screen.getByRole<HTMLButtonElement>("switch", { name: "Run Folio on" })
      .disabled,
  ).toBe(true);
});

test("deleting a status says how many Automations pause, as the core counts them", async () => {
  other = (command) =>
    command === "project_status_removal"
      ? {
          tickets: 3,
          automations: 2,
          suggested: { id: "drafting", name: "Drafting", color: "neutral" },
        }
      : undefined;
  open();
  fireEvent.click(await screen.findByRole("button", { name: /^Scheduled, / }));
  fireEvent.click(screen.getByRole("button", { name: /^Delete status/ }));

  await waitFor(() =>
    expect(
      screen.getByText(
        "Or click a step. 2 Automations here pause until you pick another step.",
      ),
    ).toBeTruthy(),
  );
});

test("an empty status deletes at once and says what paused", async () => {
  other = (command) =>
    command === "project_status_removal"
      ? { tickets: 0, automations: 1, suggested: null }
      : command === "delete_project_status"
        ? {
            project_id: "p1",
            status: { id: "drafting", name: "Drafting", color: "neutral" },
            target: null,
            tickets: [],
            previous_order: [],
            switched_off: ["a"],
          }
        : undefined;
  open();
  fireEvent.click(await screen.findByRole("button", { name: /^Drafting, / }));
  fireEvent.click(screen.getByRole("button", { name: /^Delete status/ }));

  await screen.findByText("Deleted Drafting. 1 Automation paused.");
});

test("⚡ on a status still being named waits for it to be saved", async () => {
  const added = {
    own: true,
    statuses: [
      ...statuses.statuses.slice(0, 1),
      status("Editing", "In progress"),
      ...statuses.statuses.slice(1),
    ],
  };
  other = (command) => {
    if (command === "add_project_status") return (shown = added);
    if (command === "edit_project_status") return added;
    if (command === "automation_create")
      return {
        ...automation("new", {}, { enabled: false, steps: [] }),
        trigger: null,
      };
    if (command === "automation_update")
      return automation("new", at("Editing"));
    return undefined;
  };
  open();
  const user = userEvent.setup();
  await user.click(
    await screen.findByRole("button", {
      name: "Add a status between Idea and Drafting",
    }),
  );
  await user.type(
    screen.getByRole("textbox", { name: "Status name" }),
    "Editing",
  );
  await user.click(
    screen.getByRole("button", {
      name: "Choose what happens when a ticket gets to Editing",
    }),
  );
  await user.click(await screen.findByRole("menuitem", { name: "Notify me" }));

  await waitFor(() =>
    expect(
      bridge.calls.find(([command]) => command === "automation_update")?.[1],
    ).toMatchObject({
      definition: { trigger: { to_project_status: "editing" } },
    }),
  );
});
test("Workspace settings show starts limited to a sharing Project but not private Projects", async () => {
  other = (command) =>
    command === "workspace_statuses" ? statuses : undefined;
  automations = [
    automation("Workspace start", at("Drafting")),
    automation("Sharing only", at("Drafting"), {
      conditions: [{ kind: "project", any_of: [project.id] }],
    }),
    automation("Private only", at("Drafting"), {
      conditions: [{ kind: "project", any_of: ["private"] }],
    }),
  ];
  render(
    <TestReads signal={fakeChangeSignal()}>
      <StatusLineRegion>
        <StatusFlow
          projects={[
            { ...project, status_source: "workspace" },
            { ...project, id: "private", status_source: "private" },
          ]}
        />
      </StatusLineRegion>
    </TestReads>,
  );
  await screen.findByRole("button", { name: /Workspace start, on$/ });
  expect(
    screen.getByRole("button", { name: /Sharing only, on$/ }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Private only/ })).toBeNull();
});

test("Agent starts on No project and sharing Boards, with Project conditions respected", async () => {
  automations = [
    automation("Shared", at("Drafting")),
    automation("Only Marketing", at("Scheduled"), {
      conditions: [{ kind: "project", any_of: [project.id] }],
    }),
    automation("Kind", { to: "Done" }),
  ];
  const navigate = vi.fn();
  render(
    <TestReads signal={fakeChangeSignal()}>
      <WorkflowNavigation value={navigate}>
        <section aria-label="No project">
          <ColumnStarts
            projectId={null}
            column={{ id: "drafting", kind: "In progress" }}
          />
          <ColumnStarts
            projectId={null}
            column={{ id: "scheduled", kind: "In progress" }}
          />
          <ColumnStarts
            projectId={null}
            column={{ id: "published", kind: "Done" }}
          />
        </section>
        <section aria-label="Sharing Project">
          <ColumnStarts
            projectId={project.id}
            column={{ id: "drafting", kind: "In progress" }}
          />
          <ColumnStarts
            projectId={project.id}
            column={{ id: "scheduled", kind: "In progress" }}
          />
        </section>
        <section aria-label="Private Project">
          <ColumnStarts
            projectId="private"
            column={{ id: "private-drafting", kind: "In progress" }}
          />
        </section>
      </WorkflowNavigation>
    </TestReads>,
  );
  const faces = (scope: string) =>
    within(screen.getByRole("region", { name: scope })).queryAllByRole(
      "button",
      { name: /Folio starts when a ticket gets here/ },
    );
  await waitFor(() => expect(faces("No project")).toHaveLength(2));
  expect(faces("Sharing Project")).toHaveLength(2);
  expect(faces("Private Project")).toHaveLength(0);

  fireEvent.click(faces("No project")[0]!);
  expect(navigate).toHaveBeenCalledWith({
    tab: "statuses",
    statusEdit: {
      action: "open",
      step: { id: "drafting", name: "In progress", kind: "In progress" },
    },
  });
});
