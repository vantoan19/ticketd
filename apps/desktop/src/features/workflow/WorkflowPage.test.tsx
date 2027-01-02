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
import {
  SidebarContext,
  type SidebarContextProps,
} from "@/components/ui/use-sidebar";
import { ProjectSidebarMenu } from "@/features/projects/ProjectSidebarMenu";
import { DisplayMenu } from "@/features/tickets/DisplayMenu";
import type { Project } from "@/lib/api/client";
import type { ProjectStatus } from "@/lib/api/project-statuses";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { WorkflowNavigation } from "./navigation";
import { SettingsWorkflow } from "./SettingsWorkflow";
import { StatusFlow } from "./StatusFlow";
import { WorkflowPage } from "./WorkflowPage";
import { WorkflowScopePicker } from "./WorkflowScopePicker";
import { useState } from "react";

const bridge = vi.hoisted(() => ({
  calls: [] as [string, Record<string, unknown>][],
  ticketReads: [] as Record<string, unknown>[],
  answer: (() => undefined) as (
    command: string,
    args: Record<string, unknown>,
  ) => unknown,
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: Record<string, unknown>) => {
    if (command === "workspace_change_token") return 1;
    if (command === "workspace_fields") {
      const fields = bridge.answer(command, args);
      return Array.isArray(fields) ? fields : [];
    }
    if (command === "excluded_project_fields" || command === "list_plans")
      return [];
    if (command === "find_ticket_rows") {
      bridge.ticketReads.push(args);
      return { rows: [], next_offset: null };
    }
    // Read for what starts at a status; starts.test.tsx is about them.
    if (command === "automation_list" || command === "agent_list") return [];
    bridge.calls.push([command, args]);
    return bridge.answer(command, args);
  },
}));

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.scrollIntoView ??= () => {};

const status = (
  name: string,
  kind: ProjectStatus["kind"],
  more: Partial<ProjectStatus> = {},
): ProjectStatus => ({
  id: name.toLowerCase(),
  name,
  kind,
  color: "neutral",
  default: true,
  tickets: 0,
  ...more,
});
const builtIn = (
  [
    ["Todo", "Todo"],
    ["In progress", "In progress"],
    ["In review", "In review"],
    ["Done", "Done"],
    ["Canceled", "Canceled"],
  ] as const
).map(([name, kind]) => status(name, kind, { id: null }));
const marketing = [
  status("Idea", "Todo"),
  status("Drafting", "In progress"),
  status("Scheduled", "In progress", { default: false, tickets: 3 }),
  status("Published", "Done"),
];

let statuses = { own: true, statuses: marketing };
const writes = () =>
  bridge.calls.filter(
    ([command]) => !["project_statuses", "workflow_setup"].includes(command),
  );

beforeEach(() => {
  statuses = { own: true, statuses: marketing };
  bridge.calls = [];
  bridge.ticketReads = [];
  bridge.answer = () => statuses;
});
afterEach(cleanup);

const project: Project = { id: "p1", name: "Marketing", path: "", paths: [] };

test("Edit Workspace field opens the same definition in Workspace Fields", async () => {
  const user = userEvent.setup();
  const area = {
    id: "area",
    name: "Area",
    type: "text",
    workspace: true,
    on_cards: true,
    tickets: 0,
    kept: 0,
    types: [],
    options: [],
  };
  bridge.answer = (command) =>
    command === "workspace_fields" || command === "project_fields"
      ? [area]
      : undefined;
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[project]} initialTab="fields" />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(
    screen.getByRole("combobox", { name: "Workflow settings for Workspace" }),
  );
  await user.click(await screen.findByRole("option", { name: "Marketing" }));
  await user.click(
    await screen.findByRole("button", { name: /^Area, Text, Workspace/ }),
  );
  await user.click(
    screen.getByRole("button", { name: "Edit Workspace field" }),
  );
  expect(
    ((await screen.findByRole("textbox", { name: "Name" })) as HTMLInputElement)
      .value,
  ).toBe("Area");
  expect(
    screen.getByRole("radio", { name: "Fields" }).getAttribute("aria-checked"),
  ).toBe("true");
  expect(
    screen.getByRole("combobox", { name: "Workflow settings for Workspace" }),
  ).toBeTruthy();
});

test("Settings opens Workflow on Workspace and selecting a Project reads its own statuses", async () => {
  const user = userEvent.setup();
  bridge.answer = (command) =>
    command === "workspace_statuses"
      ? { own: false, statuses: builtIn }
      : statuses;
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[project]} />
      </StatusLineRegion>
    </TestReads>,
  );

  expect(
    screen.getByRole("heading", {
      name: "Workflow",
      description: "See statuses and fields for this Workspace or a Project.",
    }),
  ).toBeTruthy();
  await user.click(
    await screen.findByRole("button", { name: "Open Everyday" }),
  );
  expect(
    await screen.findByText("The Workspace uses the built-in statuses."),
  ).toBeTruthy();
  await waitFor(() =>
    expect(bridge.ticketReads).toContainEqual(
      expect.objectContaining({
        filter: expect.objectContaining({
          project: null,
          status: "Todo",
          workspace_status_scope: true,
        }),
      }),
    ),
  );
  const picker = screen.getByRole("combobox", {
    name: "Workflow settings for Workspace",
  });
  await user.click(picker);
  await user.click(await screen.findByRole("option", { name: "Marketing" }));

  await card("Drafting");
  expect(
    screen.getByRole("combobox", { name: "Workflow settings for Marketing" }),
  ).toBeTruthy();
  expect(
    bridge.calls.every(([command]) =>
      [
        "workspace_statuses",
        "project_statuses",
        "workflow_setup",
        "workflow_counts",
      ].includes(command),
    ),
  ).toBe(true);
});

test("Everyday keeps the open step while switching views and returns focus to its workflow row", async () => {
  const user = userEvent.setup();
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[]} />
      </StatusLineRegion>
    </TestReads>,
  );

  const opener = await screen.findByRole("button", { name: "Open Everyday" });
  expect(bridge.ticketReads).toEqual([]);
  await user.click(opener);
  expect(document.activeElement).toBe(
    screen.getByRole("heading", { name: "Everyday" }),
  );
  await user.click(await card("Scheduled"));
  await user.click(screen.getByRole("radio", { name: "List" }));
  expect(
    screen.getByRole("radio", { name: "List" }).getAttribute("aria-checked"),
  ).toBe("true");
  expect((await card("Scheduled")).getAttribute("aria-pressed")).toBe("true");
  await user.click(screen.getByRole("radio", { name: "Board" }));
  expect((await card("Scheduled")).getAttribute("aria-pressed")).toBe("true");
  await user.click(screen.getByRole("button", { name: "Back to Workflow" }));
  expect(document.activeElement).toBe(
    await screen.findByRole("button", { name: "Open Everyday" }),
  );
});

test("a sharing Project asks who a status edit applies to and opens the same status", async () => {
  const user = userEvent.setup();
  bridge.answer = (command, args) =>
    command === "workspace_statuses"
      ? {
          own: true,
          statuses: [status("Scheduled", "In progress", { tickets: 6 })],
        }
      : command === "project_statuses" && args.projectId === "p1"
        ? {
            own: false,
            statuses: [status("Scheduled", "In progress", { tickets: 1 })],
          }
        : undefined;
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow
          projects={[{ ...project, status_source: "workspace" }]}
        />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(
    screen.getByRole("combobox", { name: "Workflow settings for Workspace" }),
  );
  await user.click(await screen.findByRole("option", { name: "Marketing" }));

  const step = await card("Scheduled");
  expect(step.getAttribute("aria-label")).toContain("1 ticket");
  expect(screen.getByText("Marketing uses Workspace statuses.")).toBeTruthy();
  fireEvent.keyDown(step, { key: "F2" });
  const choice = within(
    await screen.findByRole("dialog", {
      name: "Who should this change apply to?",
    }),
  );
  await user.click(
    choice.getByRole("button", { name: /^Change for the Workspace/ }),
  );
  expect(
    await screen.findByRole("list", { name: "Workspace statuses" }),
  ).toBeTruthy();
  const editor = await screen.findByRole<HTMLInputElement>("textbox", {
    name: "Status name",
  });
  expect(editor.value).toBe("Scheduled");
  await user.keyboard("{Escape}");
  await user.click(screen.getByRole("button", { name: "Back to Workflow" }));
  await user.click(screen.getByRole("radio", { name: "Fields" }));
  await user.click(screen.getByRole("radio", { name: "Workflows" }));
  await user.click(
    await screen.findByRole("button", { name: "Open Everyday" }),
  );
  await card("Scheduled");
  expect(screen.queryByRole("textbox", { name: "Status name" })).toBeNull();
  expect(
    bridge.calls.some(
      ([command]) => command === "change_project_status_source",
    ),
  ).toBe(false);
  expect(
    bridge.calls.some(([command]) => /^(add|edit|move|delete)_/.test(command)),
  ).toBe(false);
});

test.each([false, true])(
  "the private choice copies named statuses and handles a duplicate name %s",
  async (duplicateName) => {
    const user = userEvent.setup();
    const preview = {
      project_id: "p1",
      from: "workspace",
      to: "private",
      fingerprint: "copy",
      affected_tickets: 0,
      affected_trashed_tickets: 0,
      remapped_tickets: 3,
      automations: 1,
      automation_names: ["Prepare work"],
      samples: [],
    };
    statuses = { own: false, statuses: marketing };
    bridge.answer = (command, args) => {
      if (command === "preview_project_status_source") return preview;
      if (command === "change_project_status_source") {
        statuses = {
          own: true,
          statuses: [
            ...(duplicateName
              ? [
                  status("Scheduled", "In progress", {
                    id: "another-scheduled",
                  }),
                ]
              : []),
            ...marketing.map((item) => ({
              ...item,
              id: `private-${item.id}`,
            })),
          ],
        };
        return { result: "applied", value: { preview, receipt: "copy" } };
      }
      if (command === "edit_project_status") {
        statuses = {
          ...statuses,
          statuses: statuses.statuses.map((item) =>
            item.id === args.status
              ? { ...item, name: String(args.name) }
              : item,
          ),
        };
      }
      return statuses;
    };
    open({ ...project, status_source: "workspace" });
    fireEvent.keyDown(await card("Scheduled"), { key: "F2" });
    await user.click(
      screen.getByRole("button", { name: /^Change only for Marketing/ }),
    );
    expect(
      await screen.findByText(/Tickets keep their current status/, {
        selector: "p",
      }),
    ).toBeTruthy();
    expect(
      screen.getByText(
        "These Automations will no longer start for tickets in Marketing.",
      ),
    ).toBeTruthy();
    const losingCoverage = screen.getByRole("list", {
      name: "Automations losing coverage",
    });
    expect(within(losingCoverage).getByText("Prepare work")).toBeTruthy();
    expect(
      bridge.calls.some(
        ([command]) => command === "change_project_status_source",
      ),
    ).toBe(false);
    await user.click(
      screen.getByRole("button", { name: "Create Marketing’s copy" }),
    );
    if (duplicateName) {
      await screen.findByText(
        "The status changed. Choose a current status to continue.",
      );
      expect(screen.queryByRole("textbox", { name: "Status name" })).toBeNull();
      return;
    }
    const editor = await screen.findByRole<HTMLInputElement>("textbox", {
      name: "Status name",
    });
    expect(editor.value).toBe("Scheduled");
    expect(await card("Drafting")).toBeTruthy();
    fireEvent.change(editor, { target: { value: "Queued" } });
    fireEvent.keyDown(editor, { key: "Enter" });
    await card("Queued");
    expect(bridge.calls).toContainEqual([
      "edit_project_status",
      { projectId: "p1", status: "private-scheduled", name: "Queued" },
    ]);
    expect(
      bridge.calls.some(([command]) => command === "edit_workspace_status"),
    ).toBe(false);
  },
);

test.each(["stable IDs", "ambiguous step", "ambiguous neighbor"])(
  "a deferred move handles %s when names collide",
  async (scenario) => {
    const moving = status("Scheduled", "In progress", { id: "moving" });
    const beside = status("Published", "Done", { id: "beside" });
    statuses = {
      own: true,
      statuses: [
        status("Scheduled", "In progress"),
        moving,
        status("Published", "Done"),
        status("Editing", "In review"),
        beside,
      ],
    };
    render(
      <TestReads>
        <StatusLineRegion>
          <StatusFlow
            project={project}
            initialIntent={{
              action: "move",
              step:
                scenario === "ambiguous step"
                  ? { ...moving, id: "old-step" }
                  : moving,
              beside:
                scenario === "ambiguous neighbor"
                  ? { ...beside, id: "old-neighbor" }
                  : beside,
              after: false,
            }}
          />
        </StatusLineRegion>
      </TestReads>,
    );
    if (scenario === "stable IDs") {
      await waitFor(() =>
        expect(writes()).toEqual([
          [
            "move_project_status",
            { projectId: "p1", status: "moving", before: "beside" },
          ],
        ]),
      );
    } else {
      await screen.findByText(
        "The status changed. Choose a current status to continue.",
      );
      expect(writes()).toEqual([]);
    }
  },
);

test("the first edit summarizes the reach of many sharing Projects", async () => {
  const sharing: Project[] = Array.from({ length: 12 }, (_, i) => ({
    ...project,
    id: `project-${i}`,
    name: `Project ${i}`,
    status_source: "workspace",
  }));
  statuses = { own: false, statuses: marketing };
  render(
    <TestReads>
      <StatusLineRegion>
        <WorkflowPage
          projects={sharing}
          projectId="project-0"
          known
          onTickets={() => {}}
        />
      </StatusLineRegion>
    </TestReads>,
  );
  fireEvent.keyDown(await card("Scheduled"), { key: "F2" });
  const prompt = within(
    await screen.findByRole("dialog", {
      name: "Who should this change apply to?",
    }),
  );
  expect(
    prompt.getByText("Used by 12 Projects and tickets without a Project."),
  ).toBeTruthy();
});

test("a Project can choose built-ins, review a stale return to Workspace and undo it", async () => {
  const user = userEvent.setup();
  const builtin = {
    project_id: "p1",
    from: "private",
    to: "built_in",
    fingerprint: "built-ins",
    affected_tickets: 1,
    affected_trashed_tickets: 0,
    remapped_tickets: 1,
    automations: 0,
    automation_names: [],
    samples: [{ reference: "T-KQ1", from: "Scheduled", to: "In progress" }],
  };
  const sharing = {
    ...builtin,
    from: "built_in",
    to: "workspace",
    fingerprint: "shared-1",
    samples: [{ reference: "T-KQ1", from: "In progress", to: "Drafting" }],
  };
  const updated = {
    ...sharing,
    fingerprint: "shared-2",
    affected_tickets: 2,
    affected_trashed_tickets: 1,
  };
  const receipt = { preview: updated, receipt: "return-receipt" };
  bridge.answer = (command, args) => {
    if (command === "preview_project_status_source") {
      if (args.source === "built_in") return builtin;
      if (args.source === "private")
        return { ...sharing, to: "private", affected_tickets: 0, samples: [] };
      return sharing;
    }
    if (command === "change_project_status_source") {
      if (args.source === "built_in") {
        statuses = { own: false, statuses: builtIn };
        return {
          result: "applied",
          value: { preview: builtin, receipt: "built-ins-receipt" },
        };
      }
      if ((args.preview as typeof sharing).fingerprint === "shared-1")
        return { result: "changed", value: updated };
      statuses = { own: false, statuses: marketing };
      return { result: "applied", value: receipt };
    }
    if (command === "undo_project_status_source") {
      statuses = { own: false, statuses: builtIn };
      return null;
    }
    return statuses;
  };
  open({ ...project, status_source: "private" });
  await card("Scheduled");
  await user.click(
    screen.getByRole("button", { name: "Use built-in statuses…" }),
  );
  await screen.findByText("T-KQ1 · Scheduled → In progress");
  await user.click(
    screen.getByRole("button", { name: "Use built-in statuses" }),
  );
  await screen.findByText("Marketing uses the built-in statuses.");
  fireEvent.keyDown(await card("Todo"), { key: "F2" });
  expect(
    await screen.findByRole("dialog", {
      name: "Give Marketing its own statuses?",
    }),
  ).toBeTruthy();
  await user.click(screen.getByRole("button", { name: "Cancel" }));
  expect(
    bridge.calls.some(([command]) => command === "edit_project_status"),
  ).toBe(false);
  await user.click(
    screen.getByRole("button", { name: "Use Workspace statuses…" }),
  );
  await screen.findByText("T-KQ1 · In progress → Drafting");
  await user.click(
    screen.getByRole("button", { name: "Use Workspace statuses" }),
  );
  expect(await screen.findByText(/Impact changed/)).toBeTruthy();
  expect(
    screen.getByText(/2 tickets will change status in Marketing.*1 in Trash/),
  ).toBeTruthy();
  expect(
    bridge.calls.filter(
      ([command]) => command === "change_project_status_source",
    ),
  ).toHaveLength(2);
  await user.click(
    screen.getByRole("button", { name: "Use Workspace statuses" }),
  );
  await screen.findByText("Marketing uses Workspace statuses.");
  await user.click(screen.getByRole("button", { name: "Undo" }));
  await screen.findByText("Marketing uses the built-in statuses.");
  expect(bridge.calls).toContainEqual([
    "change_project_status_source",
    { projectId: "p1", source: "workspace", preview: updated },
  ]);
  expect(bridge.calls).toContainEqual([
    "undo_project_status_source",
    { change: receipt },
  ]);
});

test("Workspace deletion requires a second confirmation when impact changes", async () => {
  const user = userEvent.setup();
  const target = { id: "drafting", name: "Drafting", color: "neutral" };
  const alternative = { id: "published", name: "Published", color: "neutral" };
  const preview = {
    tickets: 3,
    trashed_tickets: 1,
    automations: 1,
    target,
    projects: [{ id: "p1", name: "Marketing", tickets: 2, trashed_tickets: 1 }],
  };
  const changed = { ...preview, tickets: 4, target: alternative };
  let attempts = 0;
  bridge.answer = (command, args) => {
    if (command === "workspace_statuses") return statuses;
    if (command === "preview_workspace_status_delete")
      return args.to === "published"
        ? { ...preview, target: alternative }
        : preview;
    if (command === "delete_workspace_status") {
      attempts++;
      if (attempts === 1) return { result: "changed", value: changed };
      statuses = {
        own: true,
        statuses: marketing.filter(({ id }) => id !== "scheduled"),
      };
      return {
        result: "applied",
        value: {
          project_id: "",
          status: marketing[2],
          target: alternative,
          tickets: [],
          previous_order: marketing.map(({ id }) => id),
        },
      };
    }
    if (command === "undo_workspace_status_removal") {
      statuses = { own: true, statuses: marketing };
      return [];
    }
    return undefined;
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow
          projects={[{ ...project, status_source: "workspace" }]}
        />
      </StatusLineRegion>
    </TestReads>,
  );
  expect(
    screen.getByText(/Used by Marketing and tickets without a Project/),
  ).toBeTruthy();
  await user.click(
    await screen.findByRole("button", { name: "Open Everyday" }),
  );
  await user.click(await card("Scheduled"));
  expect(bridge.ticketReads).toContainEqual(
    expect.objectContaining({
      filter: expect.objectContaining({
        project: null,
        status: null,
        project_statuses: ["scheduled"],
      }),
    }),
  );
  await user.click(screen.getByRole("button", { name: /Delete status/ }));
  const dialog = within(
    await screen.findByRole("dialog", { name: "Delete Scheduled?" }),
  );
  expect(dialog.getByText(/Marketing.*2 tickets/)).toBeTruthy();
  expect(dialog.getByText(/1 in Trash/, { selector: "p" })).toBeTruthy();
  expect(attempts).toBe(0);
  await user.click(dialog.getByRole("combobox", { name: "Move tickets to" }));
  await user.click(await screen.findByRole("option", { name: "Published" }));
  await waitFor(() =>
    expect(bridge.calls).toContainEqual([
      "preview_workspace_status_delete",
      { status: "scheduled", to: "published" },
    ]),
  );
  await user.click(dialog.getByRole("button", { name: "Move 3 and delete" }));
  expect(await dialog.findByText(/Impact changed/)).toBeTruthy();
  expect(attempts).toBe(1);
  await user.click(dialog.getByRole("button", { name: "Move 4 and delete" }));
  const undo = await screen.findByRole("button", { name: "Undo" });
  expect(attempts).toBe(2);
  expect(bridge.calls).toContainEqual([
    "delete_workspace_status",
    { status: "scheduled", to: "published", preview: changed },
  ]);
  await user.click(undo);
  expect(await card("Scheduled")).toBeTruthy();
});

test("canceling a Workspace kind preview leaves the status and tickets unchanged", async () => {
  const user = userEvent.setup();
  bridge.answer = (command) => {
    if (command === "workspace_statuses") return statuses;
    if (command === "preview_workspace_status_edit")
      return {
        tickets: 3,
        trashed_tickets: 0,
        projects: [],
        automations: 0,
        target: marketing[2],
      };
    return undefined;
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(
    await screen.findByRole("button", { name: "Open Everyday" }),
  );
  await user.click(await card("Scheduled"));
  await user.click(screen.getByRole("radio", { name: "In review" }));
  const dialog = within(
    await screen.findByRole("dialog", {
      name: "Change Scheduled to In review?",
    }),
  );
  expect(await dialog.findByText("3 tickets will change kind.")).toBeTruthy();
  expect(bridge.calls).toContainEqual([
    "preview_workspace_status_edit",
    { status: "scheduled", kind: "In review" },
  ]);
  await user.click(dialog.getByRole("button", { name: "Cancel" }));
  expect((await card("Scheduled")).getAttribute("aria-label")).toContain(
    "In progress",
  );
  expect(
    bridge.calls.some(([command]) => command === "edit_workspace_status"),
  ).toBe(false);
});

test("searching a long Project list keeps Fields open and restores focus after selection or Escape", async () => {
  const user = userEvent.setup();
  const name = "North American Studio with a long Project name";
  const projects = ["Mori", "Studio", "Workshop", "Gallery", name].map(
    (name, index) => ({
      ...project,
      id: `project-${index}`,
      name,
    }),
  );
  bridge.answer = (command, args) =>
    command === "project_fields" && args.projectId === "project-4"
      ? [
          {
            id: "print-size",
            name: "Print size",
            type: "text",
            on_cards: false,
            types: [],
            tickets: 0,
            kept: 0,
          },
        ]
      : undefined;
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={projects} />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(screen.getByRole("radio", { name: "Fields" }));
  const workspace = screen.getByRole("button", {
    name: "Workflow settings for Workspace",
  });
  await user.click(workspace);
  const search = await screen.findByRole("combobox", {
    name: "Search projects",
  });
  expect(document.activeElement).toBe(search);
  await user.type(search, "no such scope{Enter}");
  expect(await screen.findByText("No matches")).toBeTruthy();
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(workspace));

  await user.keyboard("{Enter}");
  await user.type(
    await screen.findByRole("combobox", { name: "Search projects" }),
    "North American",
  );
  await screen.findByRole("option", { name });
  await user.keyboard("{Enter}");
  expect(await screen.findByText("Print size")).toBeTruthy();
  expect(
    screen.getByRole("radio", { name: "Fields" }).getAttribute("aria-checked"),
  ).toBe("true");
  const projectScope = screen.getByRole("button", {
    name: `Workflow settings for ${name}`,
  });
  await waitFor(() => expect(document.activeElement).toBe(projectScope));
  await user.click(projectScope);
  await user.click(await screen.findByRole("option", { name: "Workspace" }));
  expect(
    await screen.findByText("No Workspace fields are set up."),
  ).toBeTruthy();
  expect(
    bridge.calls.filter(([command]) =>
      /^(add|edit|move|delete)_/.test(command),
    ),
  ).toEqual([]);
});

test("with zero active Projects Workflow shows Workspace without a scope picker", async () => {
  render(
    <TestReads>
      <SettingsWorkflow
        projects={[{ ...project, archived: true }]}
        initialTab="fields"
      />
    </TestReads>,
  );
  expect(screen.getByText("Workspace")).toBeTruthy();
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(
    screen.queryByRole("button", { name: "Workflow settings for Workspace" }),
  ).toBeNull();
  expect(
    await screen.findByText("No Workspace fields are set up."),
  ).toBeTruthy();
  expect(bridge.calls.some(([command]) => command === "project_fields")).toBe(
    false,
  );
});

test.each(["short", "searchable"] as const)(
  "the %s scope list and trigger distinguish Projects with the same name",
  async (kind) => {
    const user = userEvent.setup();
    const studios: Project[] = [
      { ...project, id: "studio-east", name: "Studio", path: "/east" },
      {
        ...project,
        id: "studio-west",
        name: "Studio",
        remote: "github.com/print/west",
      },
      { ...project, id: "studio-local", name: "Studio" },
    ];
    const projects =
      kind === "short"
        ? studios
        : [
            ...studios,
            { ...project, id: "mori", name: "Mori" },
            { ...project, id: "gallery", name: "Gallery" },
          ];
    const role = kind === "short" ? "combobox" : "button";
    bridge.answer = (command) =>
      command === "project_fields" ? [] : undefined;
    render(
      <TestReads>
        <StatusLineRegion>
          <SettingsWorkflow projects={projects} initialTab="fields" />
        </StatusLineRegion>
      </TestReads>,
    );
    await user.click(
      screen.getByRole(role, { name: "Workflow settings for Workspace" }),
    );
    expect(
      await screen.findByRole("option", { name: "Studio — /east" }),
    ).toBeTruthy();
    expect(
      screen.getByRole("option", { name: "Studio — studio-local" }),
    ).toBeTruthy();
    await user.click(
      screen.getByRole("option", { name: "Studio — github.com/print/west" }),
    );
    expect(
      screen.getByRole(role, {
        name: "Workflow settings for Studio — github.com/print/west",
      }),
    ).toBeTruthy();
    await waitFor(() =>
      expect(bridge.calls).toContainEqual([
        "project_fields",
        { projectId: "studio-west" },
      ]),
    );
  },
);

test("choosing a Workflow scope leaves newer focus in place", async () => {
  const user = userEvent.setup();
  const projects = ["Mori", "Studio", "Workshop", "Gallery", "Marketing"].map(
    (name) => ({
      ...project,
      id: name,
      name,
    }),
  );
  function Picker() {
    const [current, setCurrent] = useState<string>();
    return (
      <>
        <WorkflowScopePicker
          projects={projects}
          project={projects.find(({ id }) => id === current)}
          onSelect={setCurrent}
        />
        {current && (
          <button ref={(button) => button?.focus()}>New action</button>
        )}
        <button>Next action</button>
      </>
    );
  }
  render(<Picker />);
  await user.click(
    screen.getByRole("button", { name: "Workflow settings for Workspace" }),
  );
  await user.click(await screen.findByRole("option", { name: "Studio" }));
  await user.tab();
  expect(document.activeElement).toBe(
    screen.getByRole("button", { name: "Next action" }),
  );
});

function open(of: Project = project, signal = fakeChangeSignal()) {
  render(
    <TestReads signal={signal}>
      <StatusLineRegion>
        <WorkflowPage
          projects={[of]}
          known
          projectId={of.id}
          onTickets={() => {}}
        />
      </StatusLineRegion>
    </TestReads>,
  );
  return signal;
}
const card = (name: string) =>
  screen.findByRole("button", { name: new RegExp(`^${name}, `) });
const plusBetween = (left: string, right: string) =>
  screen.getByRole("button", {
    name: `Add a status between ${left} and ${right}`,
  });

test.each([undefined, "workspace"] as const)(
  "a fresh Project (%s) shows four editable built-in steps",
  async (source) => {
    statuses = { own: false, statuses: builtIn };
    open({
      ...project,
      name: "Mori",
      ...(source && { status_source: source }),
    });

    await card("Todo");
    expect(
      screen.getAllByRole("button", { name: /, step \d of 4$/ }),
    ).toHaveLength(4);
    expect(
      screen.getByText(/Mori uses the standard statuses\. Change one/),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "Add a status at the end" }),
    ).toBeTruthy();
    expect(writes()).toEqual([]);
  },
);

test("Enter adds the step after its neighbor; a refused name says why and keeps the text", async () => {
  open();
  await card("Drafting");
  bridge.answer = (command) => {
    if (command === "add_project_status")
      throw new Error("this Project already has a status named 'idea'");
    return statuses;
  };
  fireEvent.click(plusBetween("Drafting", "Scheduled"));
  const field = () => screen.getByRole("textbox", { name: "Status name" });
  fireEvent.change(field(), { target: { value: "idea" } });
  fireEvent.keyDown(field(), { key: "Enter" });

  expect((await screen.findByRole("alert")).textContent).toBe(
    "this Project already has a status named 'idea'",
  );
  expect((field() as HTMLInputElement).value).toBe("idea");

  const editing = status("Editing", "In progress", { default: false });
  bridge.answer = (command) =>
    command === "add_project_status"
      ? (statuses = {
          own: true,
          statuses: [...marketing.slice(0, 2), editing, ...marketing.slice(2)],
        })
      : statuses;
  fireEvent.change(field(), { target: { value: " Editing " } });
  fireEvent.keyDown(field(), { key: "Enter" });

  await card("Editing");
  expect(writes().at(-1)).toEqual([
    "add_project_status",
    {
      projectId: "p1",
      name: "Editing",
      kind: "In progress",
      color: "teal",
      after: "drafting",
    },
  ]);
  await waitFor(() =>
    expect(document.activeElement?.getAttribute("aria-label")).toBe(
      "Add a status between Editing and Scheduled",
    ),
  );
});

test("the status name keeps its caret when typing starts before automatic focus", async () => {
  open();
  await card("Drafting");
  vi.useFakeTimers();
  try {
    fireEvent.click(plusBetween("Idea", "Drafting"));
    const name = screen.getByRole<HTMLInputElement>("textbox", {
      name: "Status name",
    });
    name.focus();
    fireEvent.change(name, { target: { value: "E" } });

    act(() => vi.runOnlyPendingTimers());

    expect(name.selectionStart).toBe(1);
    expect(name.selectionEnd).toBe(1);
  } finally {
    vi.useRealTimers();
  }
});

test("Esc and an empty name take a new step away without saving", async () => {
  open();
  await card("Drafting");
  for (const key of ["Escape", "Enter"]) {
    fireEvent.click(plusBetween("Idea", "Drafting"));
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Status name" }), {
      key,
    });
    await waitFor(() =>
      expect(screen.queryByRole("textbox", { name: "Status name" })).toBeNull(),
    );
  }
  expect(
    screen.getAllByRole("button", { name: /, step \d of 4$/ }),
  ).toHaveLength(4);
  expect(writes()).toEqual([]);
});

test("a change from elsewhere arrives without losing the name being typed", async () => {
  const signal = open();
  await card("Drafting");
  fireEvent.keyDown(await card("Drafting"), { key: "F2" });
  const field = screen.getByRole("textbox", { name: "Status name" });
  fireEvent.change(field, { target: { value: "Writ" } });

  statuses = {
    own: true,
    statuses: [...marketing, status("Archived", "Done", { default: false })],
  };
  await act(async () => signal.change());

  await card("Archived");
  expect(
    (screen.getByRole("textbox", { name: "Status name" }) as HTMLInputElement)
      .value,
  ).toBe("Writ");
});

test("Alt and an arrow move a step, keep focus on it and announce it", async () => {
  open();
  const scheduled = await card("Scheduled");
  bridge.answer = (command) =>
    command === "move_project_status"
      ? (statuses = {
          own: true,
          statuses: [
            marketing[0]!,
            marketing[2]!,
            marketing[1]!,
            marketing[3]!,
          ],
        })
      : statuses;
  scheduled.focus();
  fireEvent.keyDown(scheduled, { key: "ArrowLeft", altKey: true });

  await waitFor(() =>
    expect(writes()).toEqual([
      [
        "move_project_status",
        { projectId: "p1", status: "scheduled", before: "drafting" },
      ],
    ]),
  );
  expect(document.activeElement?.getAttribute("aria-label")).toMatch(
    /^Scheduled, .*step 2 of 4$/,
  );
  expect(screen.getByText("Moved Scheduled to step 2 of 4.")).toBeTruthy();
});

test("two quick moves never show an older order", async () => {
  open();
  const answers: (() => void)[] = [];
  bridge.answer = (command) => {
    if (command !== "move_project_status") return statuses;
    const order = answers.length
      ? [marketing[2]!, marketing[0]!, marketing[1]!, marketing[3]!]
      : [marketing[0]!, marketing[2]!, marketing[1]!, marketing[3]!];
    return new Promise((done) =>
      answers.push(() => done((statuses = { own: true, statuses: order }))),
    );
  };
  const press = async () =>
    fireEvent.keyDown(await card("Scheduled"), {
      key: "ArrowLeft",
      altKey: true,
    });
  const step = async () =>
    (await card("Scheduled")).getAttribute("aria-label")!.match(/step \d/)![0];
  await card("Scheduled");
  await press();
  await press();
  expect(await step()).toBe("step 1");

  await act(async () => answers[0]!());
  await waitFor(() => expect(answers).toHaveLength(2));
  expect(await step()).toBe("step 1");
  await act(async () => answers[1]!());
  expect(await step()).toBe("step 1");
});

test("deleting a used status asks where its tickets go, and Undo says what stayed", async () => {
  const removal = {
    project_id: "p1",
    status: { id: "scheduled", name: "Scheduled", color: "neutral" },
    target: { id: "drafting", name: "Drafting", color: "neutral" },
    tickets: ["T-1", "T-2", "T-3"].map((reference) => ({
      reference,
      history_number: 7,
    })),
    previous_order: ["idea", "drafting", "scheduled", "published"],
  };
  open();
  await card("Scheduled");
  bridge.answer = (command) => {
    if (command === "project_status_removal")
      return { tickets: 3, suggested: removal.target };
    if (command === "delete_project_status") {
      statuses = {
        own: true,
        statuses: marketing.filter((one) => one.id !== "scheduled"),
      };
      return removal;
    }
    if (command === "undo_project_status_removal") {
      statuses = { own: true, statuses: marketing };
      return ["T-2"];
    }
    return statuses;
  };
  fireEvent.click(await card("Scheduled"));
  fireEvent.click(screen.getByRole("button", { name: "Delete status…" }));

  const confirm = await screen.findByRole("button", {
    name: "Move 3 and delete",
  });
  expect((await card("Drafting")).textContent).toContain("0 + 3");
  fireEvent.click(confirm);
  await waitFor(() =>
    expect(document.activeElement?.getAttribute("aria-label")).toMatch(
      /^Published, /,
    ),
  );

  expect(
    await screen.findByText("Deleted Scheduled. 3 tickets moved to Drafting."),
  ).toBeTruthy();
  expect(writes()).toContainEqual([
    "delete_project_status",
    { projectId: "p1", status: "scheduled", to: "drafting" },
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));

  expect(
    await screen.findByText(
      "Restored Scheduled. 1 ticket moved since and stayed.",
    ),
  ).toBeTruthy();
  expect(writes()).toContainEqual(["undo_project_status_removal", { removal }]);
});

test("the last Done status stays, and the panel says why", async () => {
  open();
  fireEvent.click(await card("Published"));

  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: /^Delete status/ })
      .disabled,
  ).toBe(true);
  expect(screen.getByText("Marketing needs one Done status.")).toBeTruthy();
});

test("an archived Project offers no edit", async () => {
  open({ ...project, archived: true });
  fireEvent.click(await card("Idea"));
  fireEvent.keyDown(await card("Idea"), { key: "F2" });

  expect(screen.getByText(/Marketing is archived/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^Add a status/ })).toBeNull();
  expect(screen.queryByRole("textbox")).toBeNull();
});

test("the Display menu of one Project opens its workflow", async () => {
  const openWorkflow = vi.fn();
  render(
    <WorkflowNavigation value={openWorkflow}>
      <DisplayMenu onError={() => {}} project="p1" />
    </WorkflowNavigation>,
  );
  fireEvent.click(screen.getByRole("button", { name: /^Display/ }));
  fireEvent.click(await screen.findByText("Edit workflow…"));

  expect(openWorkflow).toHaveBeenCalledWith("p1");
});

test("Workflow… in the narrow navigation closes it", async () => {
  const openWorkflow = vi.fn();
  const setOpenMobile = vi.fn();
  render(
    <SidebarContext value={{ setOpenMobile } as unknown as SidebarContextProps}>
      <WorkflowNavigation value={openWorkflow}>
        <ProjectSidebarMenu
          project={project}
          active={false}
          onOpen={() => {}}
          onChange={async () => {}}
        >
          <button type="button">Marketing</button>
        </ProjectSidebarMenu>
      </WorkflowNavigation>
    </SidebarContext>,
  );
  fireEvent.contextMenu(screen.getByRole("button", { name: "Marketing" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "Workflow…" }));

  expect(openWorkflow).toHaveBeenCalledWith("p1");
  expect(setOpenMobile).toHaveBeenCalledWith(false);
});

test("Esc in the panel's Name box takes back a new status or a rename", async () => {
  open();
  await card("Drafting");
  const box = () =>
    screen.getByRole<HTMLInputElement>("textbox", { name: "Name" });

  fireEvent.click(await card("Drafting"));
  fireEvent.change(box(), { target: { value: "Writing" } });
  fireEvent.keyDown(box(), { key: "Escape" });
  expect(box().value).toBe("Drafting");
  fireEvent.blur(box());

  fireEvent.click(plusBetween("Idea", "Drafting"));
  fireEvent.change(box(), { target: { value: "Review" } });
  fireEvent.keyDown(box(), { key: "Escape" });
  expect(screen.queryByRole("textbox", { name: "Status name" })).toBeNull();
  expect(
    screen.getAllByRole("button", { name: /, step \d of 4$/ }),
  ).toHaveLength(4);
  expect(writes()).toEqual([]);
});

test("arrow keys move between kinds and colors, and only a choice saves", async () => {
  const user = userEvent.setup();
  open();
  await user.click(await card("Drafting"));
  for (const group of ["Kind", "Color"]) {
    const radios = within(
      screen.getByRole("radiogroup", { name: group }),
    ).getAllByRole("radio");
    const checked = radios.findIndex(
      (radio) => radio.getAttribute("aria-checked") === "true",
    );
    radios[checked]!.focus();
    const before = writes().length;
    await user.keyboard("{ArrowRight>2/}");
    // Radix chooses a moment after the focus moves.
    await act(() => new Promise((done) => setTimeout(done, 10)));
    expect(writes()).toHaveLength(before);
    expect(document.activeElement).not.toBe(radios[checked]);
    await user.keyboard(" ");
    await waitFor(() => expect(writes()).toHaveLength(before + 1));
  }
});

test("the last Canceled status is deleted at once, and its tickets show Canceled", async () => {
  const rejected = status("Rejected", "Canceled", { tickets: 3 });
  statuses = { own: true, statuses: [...marketing, rejected] };
  bridge.answer = (command) => {
    if (command === "project_status_removal")
      return { tickets: 3, suggested: null };
    if (command !== "delete_project_status") return statuses;
    statuses = { own: true, statuses: marketing };
    return {
      project_id: "p1",
      status: { id: "rejected", name: "Rejected", color: "neutral" },
      target: null,
      tickets: ["T-1", "T-2", "T-3"].map((reference) => ({
        reference,
        history_number: 1,
      })),
      previous_order: [],
      switched_off: ["a1"],
    };
  };
  open();
  fireEvent.click(await card("Rejected"));
  fireEvent.click(screen.getByRole("button", { name: "Delete status…" }));
  expect(
    await screen.findByText("Deleted Rejected. 1 Automation paused."),
  ).toBeTruthy();
  expect(writes()).toContainEqual([
    "delete_project_status",
    { projectId: "p1", status: "rejected", to: null },
  ]);
});

test("closing a panel by keyboard puts the focus back on the step", async () => {
  const user = userEvent.setup();
  open();
  (await card("Drafting")).focus();
  await user.keyboard("{Enter}{Escape}");
  expect(document.activeElement).toBe(await card("Drafting"));
});

test("a new status that goes without a name gives its + the focus back", async () => {
  open();
  await card("Drafting");
  const plus = () => plusBetween("Idea", "Drafting");
  const box = () => screen.queryByRole("textbox", { name: "Status name" });

  fireEvent.click(plus());
  // An input method's Escape only drops the word being composed.
  for (const name of ["Status name", "Name"]) {
    fireEvent.keyDown(screen.getByRole("textbox", { name }), {
      key: "Escape",
      isComposing: true,
    });
    expect(box()).toBeTruthy();
  }
  fireEvent.keyDown(box()!, { key: "Escape" });
  await waitFor(() => expect(document.activeElement).toBe(plus()));

  plus().blur();
  fireEvent.click(plus());
  fireEvent.click(screen.getByRole("button", { name: "Close panel" }));
  await waitFor(() => expect(document.activeElement).toBe(plus()));
  expect(box()).toBeNull();
});

test("a name typed while its save runs is saved when the person has left", async () => {
  let land!: () => void;
  const renamed = (name: string) => ({
    own: true,
    statuses: marketing.map((one) =>
      one.name === "Drafting" ? { ...one, name } : one,
    ),
  });
  bridge.answer = (command) => {
    if (command !== "edit_project_status") return statuses;
    if (statuses.statuses.some((one) => one.name === "Drafting"))
      return new Promise((done) => {
        land = () => done((statuses = renamed("Writing")));
      });
    return (statuses = renamed("Writing copy"));
  };
  open();
  fireEvent.keyDown(await card("Drafting"), { key: "F2" });
  const box = screen.getByRole<HTMLInputElement>("textbox", {
    name: "Status name",
  });
  box.focus();
  fireEvent.change(box, { target: { value: "Writing" } });
  fireEvent.keyDown(box, { key: "Enter" });
  await waitFor(() => expect(writes()).toHaveLength(1));
  fireEvent.change(box, { target: { value: "Writing copy" } });
  act(() => box.blur());
  await act(async () => land());
  await waitFor(() => expect(writes()).toHaveLength(2));
  expect(writes()[1]).toMatchObject([
    "edit_project_status",
    { name: "Writing copy" },
  ]);
});

test("Escape on a card drops the typed name, though the box still loses the focus", async () => {
  open();
  await card("Drafting");
  const plus = () => plusBetween("Idea", "Drafting");
  const typeOnCard = (name: string) => {
    const box = screen.getByRole("textbox", { name: "Status name" });
    box.focus();
    fireEvent.change(box, { target: { value: name } });
    fireEvent.keyDown(box, { key: "Escape" });
    return box;
  };

  fireEvent.click(plus());
  const fresh = typeOnCard("Printing");
  await waitFor(() => expect(fresh.isConnected).toBe(false));
  await waitFor(() => expect(document.activeElement).toBe(plus()));
  expect(
    screen.getAllByRole("button", { name: /, step \d of 4$/ }),
  ).toHaveLength(4);
  expect(writes()).toEqual([]);

  fireEvent.keyDown(await card("Drafting"), { key: "F2" });
  typeOnCard("Writing");
  const drafting = await card("Drafting");
  await waitFor(() => expect(document.activeElement).toBe(drafting));
  expect(writes()).toEqual([]);
});

test("with no Automation to pause, a deletion says where its tickets went", async () => {
  statuses = {
    own: true,
    statuses: [...marketing, status("Rejected", "Canceled", { tickets: 1 })],
  };
  bridge.answer = (command) => {
    if (command === "project_status_removal")
      return { tickets: 1, suggested: null };
    if (command !== "delete_project_status") return statuses;
    statuses = { own: true, statuses: marketing };
    return {
      project_id: "p1",
      status: { id: "rejected", name: "Rejected", color: "neutral" },
      target: null,
      tickets: [{ reference: "T-1", history_number: 1 }],
      previous_order: [],
    };
  };
  open();
  fireEvent.click(await card("Rejected"));
  fireEvent.click(screen.getByRole("button", { name: "Delete status…" }));
  expect(
    await screen.findByText("Deleted Rejected. 1 ticket now shows Canceled."),
  ).toBeTruthy();
});

test("a first named workflow shows older computers, applies one setup request and offers Undo", async () => {
  const user = userEvent.setup();
  const bugs = {
    id: "bugs",
    name: "Bug Fixing",
    about: "",
    project_id: null,
    copy_of: null,
    steps: [],
  };
  const setup: { ticket_types: never[]; workflows: (typeof bugs)[] } = {
    ticket_types: [],
    workflows: [],
  };
  const preview = {
    basis: "older-device-review",
    affected_tickets: 0,
    requires_review: true,
    automations_paused: 0,
    mappings: [],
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
  let current = setup;
  bridge.answer = (command, args) => {
    if (command === "workspace_statuses") return statuses;
    if (command === "workflow_setup") return current;
    if (command === "workflow_counts") return { ticket_types: {}, steps: {} };
    if (command === "change_setup") {
      if ((args.request as { basis?: string }).basis !== preview.basis)
        return { kind: "review", ...preview };
      current = { ...setup, workflows: [bugs] };
      return {
        kind: "applied",
        change: "made-bugs",
        setup: current,
        affected_tickets: 0,
      };
    }
    if (command === "undo_setup") {
      current = setup;
      return { setup, restored_tickets: 0, skipped_tickets: [] };
    }
    return undefined;
  };

  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(await screen.findByRole("button", { name: "New workflow" }));
  const create = screen.getByRole("dialog", { name: "New workflow" });
  await user.type(
    within(create).getByRole("textbox", { name: "Name" }),
    "Bug Fixing",
  );
  await user.click(
    within(create).getByRole("button", { name: "Create workflow" }),
  );
  const review = await screen.findByRole("dialog", {
    name: "Create Bug Fixing?",
  });
  expect(await within(review).findByText(/Mac mini/)).toBeTruthy();
  await user.click(
    within(review).getByRole("button", { name: "Create workflow" }),
  );
  expect(
    await screen.findByRole("heading", { name: "Bug Fixing" }),
  ).toBeTruthy();
  expect(bridge.calls).toContainEqual([
    "change_setup",
    {
      requestId: expect.any(String),
      request: {
        basis: preview.basis,
        changes: [{ kind: "save_workflow", name: "Bug Fixing" }],
      },
    },
  ]);
  await user.click(await screen.findByRole("button", { name: "Undo" }));
  expect(
    await screen.findByRole("button", { name: "New workflow" }),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Open Bug Fixing" })).toBeNull();
});

test("deleting a named step uses the returned status choices and the reviewed basis", async () => {
  const user = userEvent.setup();
  const doing = {
    ...status("Fixing", "In progress", { tickets: 2 }),
    id: "fixing",
    start: false,
  };
  const todo = { ...status("Needs triage", "Todo"), id: "triage", start: true };
  const done = { ...status("Done", "Done"), id: "done", start: false };
  const bugs = {
    id: "bugs",
    name: "Bug Fixing",
    about: "",
    project_id: null,
    copy_of: null,
    steps: [todo, doing, done],
  };
  const setup = { ticket_types: [], workflows: [bugs] };
  const preview = {
    kind: "review",
    basis: "moving-fixing",
    affected_tickets: 2,
    requires_review: true,
    older_devices: [],
    inactive_devices: [],
    automations_paused: 1,
    mappings: [
      {
        key: "from-fixing",
        source: doing,
        workflow_id: bugs.id,
        count: 2,
        suggested: todo,
        choices: [todo, done],
      },
    ],
  };
  bridge.answer = (command, args) => {
    if (command === "workspace_statuses") return statuses;
    if (command === "workflow_setup") return setup;
    if (command === "workflow_counts")
      return { ticket_types: {}, steps: { fixing: 2 } };
    if (command === "change_setup")
      return (args.request as { basis?: string }).basis
        ? {
            kind: "applied",
            change: "removed",
            affected_tickets: 2,
            setup: { ...setup, workflows: [{ ...bugs, steps: [todo, done] }] },
          }
        : preview;
    return undefined;
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(
    await screen.findByRole("button", { name: "Open Bug Fixing" }),
  );
  await user.click(screen.getByRole("button", { name: /Fixing, In progress/ }));
  await user.click(screen.getByRole("button", { name: "Delete status…" }));
  const dialog = await screen.findByRole("dialog", { name: "Delete Fixing?" });
  expect(within(dialog).getByText("1 Automation will pause.")).toBeTruthy();
  await user.click(
    within(dialog).getByRole("combobox", { name: /New status for Fixing/ }),
  );
  await user.click(await screen.findByRole("option", { name: "Done" }));
  await user.click(within(dialog).getByRole("button", { name: "Delete step" }));
  expect(bridge.calls).toContainEqual([
    "change_setup",
    {
      requestId: expect.any(String),
      request: {
        changes: [{ kind: "delete_step", id: "fixing" }],
        basis: "moving-fixing",
        moves: { "from-fixing": "done" },
      },
    },
  ]);
  expect(await screen.findByRole("button", { name: "Undo" })).toBeTruthy();
});

test("clicking a workflow name renames it, and deleting it lets its types choose a replacement", async () => {
  const user = userEvent.setup();
  const todo = {
    id: "triage",
    name: "Needs triage",
    kind: "Todo",
    color: "neutral",
    default: true,
    start: true,
  };
  const done = {
    ...todo,
    id: "done",
    name: "Done",
    kind: "Done",
    start: false,
  };
  const bug = {
    id: "bug",
    name: "Bug",
    color: "red",
    icon: "",
    about: "",
    agent_id: null,
    instructions: "",
    description: "",
    workflow_id: "bugs",
  };
  const bugs = {
    id: "bugs",
    name: "Bug Fixing",
    about: "",
    project_id: null,
    copy_of: null,
    steps: [todo, done],
  };
  const replacement = { ...bugs, id: "backup", name: "Alternative" };
  let setup = { ticket_types: [bug], workflows: [bugs, replacement] };
  bridge.answer = (command, args) => {
    if (command === "workspace_statuses") return statuses;
    if (command === "workflow_setup") return setup;
    if (command === "workflow_counts") return { ticket_types: {}, steps: {} };
    if (command === "change_setup") {
      const request = args.request as {
        changes: Array<{ kind: string; name?: string; types_follow?: string }>;
      };
      const change = request.changes[0]!;
      if (change.kind === "save_workflow")
        setup = {
          ...setup,
          workflows: [{ ...bugs, name: change.name! }, replacement],
        };
      if (change.kind === "delete_workflow")
        setup = {
          ticket_types: [{ ...bug, workflow_id: change.types_follow! }],
          workflows: [replacement],
        };
      return {
        kind: "applied",
        change: change.kind,
        setup,
        affected_tickets: 0,
      };
    }
    return undefined;
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(
    await screen.findByRole("button", { name: "Open Bug Fixing" }),
  );
  await user.click(screen.getByRole("button", { name: "Bug Fixing" }));
  const name = screen.getByRole("textbox", { name: "Workflow name" });
  await user.clear(name);
  await user.type(name, "Repair{Enter}");
  expect(await screen.findByRole("heading", { name: "Repair" })).toBeTruthy();
  await user.click(screen.getByRole("button", { name: "More for Repair" }));
  await user.click(await screen.findByRole("menuitem", { name: "Delete…" }));
  const dialog = screen.getByRole("dialog", { name: "Delete Repair?" });
  await user.click(
    within(dialog).getByRole("combobox", {
      name: "Workflow for its ticket types",
    }),
  );
  await user.click(await screen.findByRole("option", { name: "Alternative" }));
  await user.click(
    within(dialog).getByRole("button", { name: "Delete workflow" }),
  );
  expect(
    await screen.findByRole("button", { name: "Open Alternative" }),
  ).toBeTruthy();
  expect(bridge.calls).toContainEqual([
    "change_setup",
    {
      requestId: expect.any(String),
      request: {
        changes: [
          { kind: "delete_workflow", id: "bugs", types_follow: "backup" },
        ],
      },
    },
  ]);
});

test("a workflow row offers the scoped actions and shows who uses it", async () => {
  const user = userEvent.setup();
  const todo = { ...status("Needs triage", "Todo"), id: "triage", start: true };
  const done = { ...status("Fixed", "Done"), id: "fixed", start: false };
  const bugs = {
    id: "bugs",
    name: "Bug Fixing",
    about: "",
    project_id: null,
    copy_of: null,
    steps: [todo, done],
  };
  const bug = {
    id: "bug",
    name: "Bug",
    color: "red",
    icon: "",
    about: "",
    description: "",
    instructions: "",
    agent_id: null,
    workflow_id: bugs.id,
  };
  const everyday = {
    ...bugs,
    id: "00000000-0000-4000-8000-000000000001",
    name: "Everyday",
    steps: [],
  };
  let setup = { ticket_types: [bug], workflows: [bugs, everyday] };
  bridge.answer = (command, args) => {
    if (command === "workspace_statuses") return statuses;
    if (command === "workflow_setup") return setup;
    if (command === "workflow_counts")
      return {
        ticket_types: {},
        steps: { triage: args.project == null ? 3 : 2 },
      };
    if (command === "change_setup") {
      const change = (args.request as { changes: { name: string }[] })
        .changes[0]!;
      setup = {
        ...setup,
        workflows: [{ ...bugs, name: change.name }, everyday],
      };
      return { kind: "applied", change: "rename", setup, affected_tickets: 0 };
    }
    return undefined;
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[project]} />
      </StatusLineRegion>
    </TestReads>,
  );
  const more = await screen.findByRole("button", {
    name: "More for Bug Fixing",
  });
  await user.click(more);
  const menu = screen.getByRole("menu");
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent?.trim()),
  ).toEqual([
    "Add a step",
    "Rename…",
    "New workflow from this one…",
    "Who uses this workflow?",
    "Delete…",
  ]);
  await user.click(
    within(menu).getByRole("menuitem", { name: "Who uses this workflow?" }),
  );
  const usage = await screen.findByRole("dialog", {
    name: "Who uses Bug Fixing?",
  });
  expect(within(usage).getByText("Bug", { exact: true })).toBeTruthy();
  expect(await within(usage).findByText("Marketing")).toBeTruthy();
  expect(await within(usage).findByText("2 tickets")).toBeTruthy();
  expect(await within(usage).findByText("No project")).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(more);

  await user.click(more);
  await user.click(
    screen.getByRole("menuitem", { name: "New workflow from this one…" }),
  );
  const copy = await screen.findByRole("dialog", { name: "New workflow" });
  expect(
    within(copy)
      .getByRole("radio", { name: "Bug Fixing" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  await user.keyboard("{Escape}");

  await user.click(more);
  await user.click(screen.getByRole("menuitem", { name: "Rename…" }));
  const rename = await screen.findByRole("dialog", {
    name: "Rename Bug Fixing",
  });
  const name = within(rename).getByRole("textbox", { name: "Name" });
  await user.clear(name);
  await user.type(name, "Repair");
  await user.click(within(rename).getByRole("button", { name: "Rename" }));
  expect(
    await screen.findByRole("button", { name: "Open Repair" }),
  ).toBeTruthy();
  expect(bridge.calls).toContainEqual([
    "change_setup",
    {
      requestId: expect.any(String),
      request: {
        changes: [{ kind: "save_workflow", id: bugs.id, name: "Repair" }],
      },
    },
  ]);

  await user.click(screen.getByRole("button", { name: "More for Everyday" }));
  expect(screen.queryByRole("menuitem", { name: "Delete…" })).toBeNull();
  expect(screen.queryByRole("menuitem", { name: "Rename…" })).toBeNull();
});

test("an outcome keeps its identity while changing its target and enabling the move rule", async () => {
  const user = userEvent.setup();
  const todo = { ...status("Triage", "Todo"), id: "triage", start: true };
  const review = {
    ...status("Check fix", "In review"),
    id: "check",
    start: false,
    outcomes: [{ id: "pass", name: "Pass", to: { kind: "step", id: "fixed" } }],
  };
  const done = { ...status("Fixed", "Done"), id: "fixed", start: false };
  const workflow = {
    id: "bugs",
    name: "Bug Fixing",
    about: "",
    project_id: null,
    copy_of: null,
    steps: [todo, review, done],
  };
  const setup = { ticket_types: [], workflows: [workflow] };
  bridge.answer = (command) => {
    if (command === "workspace_statuses") return statuses;
    if (command === "workflow_setup") return setup;
    if (command === "workflow_counts") return { ticket_types: {}, steps: {} };
    if (command === "change_setup")
      return { kind: "applied", change: "edit", setup, affected_tickets: 0 };
    return undefined;
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(
    await screen.findByRole("button", { name: "Open Bug Fixing" }),
  );
  await user.click(
    await screen.findByRole("button", { name: /Check fix, In review/ }),
  );
  const name = screen.getByRole("textbox", { name: "Outcome 1 name" });
  await user.clear(name);
  await user.type(name, "Needs a reply");
  fireEvent.keyDown(
    screen.getByRole("combobox", { name: "Outcome 1 leads to" }),
    { key: "Enter" },
  );
  await user.click(await screen.findByRole("option", { name: /^Needs info/ }));
  await user.click(
    screen.getByRole("switch", { name: "Only move where its outcomes lead" }),
  );
  await user.click(screen.getByRole("button", { name: "Save outcomes" }));
  expect(bridge.calls).toContainEqual([
    "change_setup",
    {
      requestId: expect.any(String),
      request: {
        changes: [
          {
            kind: "save_step",
            workflow: "bugs",
            id: "check",
            entries: {
              outcomes: [
                {
                  id: "pass",
                  name: "Needs a reply",
                  to: { kind: "needs_info" },
                },
              ],
              only_outcomes: true,
            },
          },
        ],
      },
    },
  ]);
});

test("a Project sharing Everyday asks which workflow owns the outcome edit", async () => {
  const user = userEvent.setup();
  const scheduled = { ...status("Scheduled", "In progress"), start: true };
  bridge.answer = (command) => {
    if (command === "workspace_statuses")
      return { own: true, statuses: [scheduled] };
    if (command === "project_statuses")
      return { own: false, statuses: [scheduled] };
    if (command === "workflow_setup")
      return {
        ticket_types: [],
        workflows: [
          {
            id: "00000000-0000-4000-8000-000000000001",
            name: "Everyday",
            about: "",
            project_id: null,
            copy_of: null,
            steps: [scheduled],
          },
        ],
      };
    return undefined;
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow
          projects={[{ ...project, status_source: "workspace" }]}
        />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(
    screen.getByRole("combobox", { name: "Workflow settings for Workspace" }),
  );
  await user.click(await screen.findByRole("option", { name: "Marketing" }));
  await user.click(await card("Scheduled"));
  await user.click(
    await screen.findByRole(
      "button",
      { name: "Edit outcomes…" },
      { timeout: 1500 },
    ),
  );
  const scope = await screen.findByRole("dialog", {
    name: "Who should this change apply to?",
  });
  await user.click(
    within(scope).getByRole("button", { name: /^Change for the Workspace/ }),
  );
  expect(
    await screen.findByRole("button", { name: "Add an outcome" }),
  ).toBeTruthy();
  expect(writes().some(([command]) => command === "change_setup")).toBe(false);
});

test("a Project’s first shared step edit copies the workflow and edits it in one submission", async () => {
  const user = userEvent.setup();
  const studio = {
    id: "studio",
    name: "Studio",
    path: "",
    paths: [],
    archived: false,
    remote: null,
    status_source: "workspace",
  } satisfies Project;
  const bugs = {
    id: "bugs",
    name: "Bug Fixing",
    about: "",
    project_id: null,
    copy_of: null,
    steps: [
      {
        id: "triage",
        name: "Triage",
        kind: "Todo",
        color: "neutral",
        default: true,
        start: true,
      },
      {
        id: "done",
        name: "Done",
        kind: "Done",
        color: "green",
        default: true,
        start: false,
      },
    ],
  };
  const initial = {
    ticket_types: [
      {
        id: "bug",
        name: "Bug",
        color: "red",
        icon: "bug",
        about: "",
        description: "",
        agent_id: null,
        instructions: "",
        workflow_id: bugs.id,
      },
    ],
    workflows: [bugs],
    follows: [
      {
        project_id: studio.id,
        ticket_type_id: "bug",
        workflow_id: bugs.id,
        choice: null,
      },
    ],
  };
  const copy = {
    ...bugs,
    id: "studio-bugs",
    project_id: studio.id,
    copy_of: bugs.id,
  };
  let current: unknown = initial;
  bridge.answer = (command) => {
    if (command === "workflow_setup") return current;
    if (command === "workflow_counts") return { ticket_types: {}, steps: {} };
    if (command === "workspace_statuses")
      return { own: false, statuses: builtIn };
    if (command === "change_setup") {
      current = {
        ...initial,
        workflows: [bugs, copy],
        follows: initial.follows.map((follow) => ({
          ...follow,
          workflow_id: copy.id,
        })),
      };
      return {
        kind: "applied",
        change: "copied",
        setup: current,
        affected_tickets: 0,
      };
    }
    return undefined;
  };

  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[studio]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(
    screen.getByRole("combobox", { name: "Workflow settings for Workspace" }),
  );
  await user.click(await screen.findByRole("option", { name: "Studio" }));
  await user.click(
    await screen.findByRole("button", { name: "Open Bug Fixing" }),
  );
  const giveCopy = screen.getByRole("button", {
    name: "Give Studio its own copy",
  });
  await user.click(giveCopy);
  const copyPreview = await screen.findByRole("dialog", {
    name: "Give Studio its own copy?",
  });
  expect(
    within(copyPreview).getByText(
      /Later changes to the Workspace’s Bug Fixing/,
    ),
  ).toBeTruthy();
  expect(
    within(copyPreview).getByText("No Agent starts because of this change."),
  ).toBeTruthy();
  await user.keyboard("{Escape}");

  await user.click(screen.getByRole("button", { name: "More for Bug Fixing" }));
  await user.click(screen.getByRole("menuitem", { name: "Add a step" }));
  const add = screen.getByRole("dialog", { name: "Add step" });
  await user.type(
    within(add).getByRole("textbox", { name: "Name" }),
    "Reproduce",
  );
  await user.click(within(add).getByRole("button", { name: "Add step" }));
  const scope = await screen.findByRole("dialog", {
    name: "Who should this change apply to?",
  });
  expect(
    within(scope).getByRole("radio", {
      name: /Only Studio.*Later Workspace changes won’t reach it/,
    }),
  ).toBeTruthy();
  expect(
    within(scope).getByText("No Agent starts because of this change."),
  ).toBeTruthy();
  expect(screen.queryByRole("dialog", { name: "Add step" })).toBeNull();
  expect(writes().filter(([command]) => command === "change_setup")).toEqual(
    [],
  );
  await user.click(
    within(scope).getByRole("button", { name: "Give Studio its own copy" }),
  );
  await screen.findByRole("button", { name: "Studio’s own Bug Fixing" });
  expect(writes().filter(([command]) => command === "change_setup")).toEqual([
    [
      "change_setup",
      {
        requestId: expect.any(String),
        request: {
          changes: [
            {
              kind: "copy_project_workflow",
              project: studio.id,
              workflow: bugs.id,
              edits: [
                {
                  kind: "save_step",
                  id: expect.any(String),
                  entries: {
                    name: "Reproduce",
                    kind: "In progress",
                    color: "neutral",
                  },
                },
              ],
            },
          ],
        },
      },
    ],
  ]);
});

test("returning to the Workspace names the steps an unused Project copy will lose and Undo brings it back", async () => {
  const user = userEvent.setup();
  const studio = {
    id: "studio",
    name: "Studio",
    path: "",
    paths: [],
    archived: false,
    remote: null,
    status_source: "workspace",
  } satisfies Project;
  const triage = { ...status("Needs triage", "Todo"), start: true };
  const done = { ...status("Done", "Done"), start: false };
  const bugs = {
    id: "bugs",
    name: "Bug Fixing",
    about: "",
    project_id: null,
    copy_of: null,
    steps: [triage, done],
  };
  const copy = {
    ...bugs,
    id: "studio-bugs",
    name: "Studio quality checks",
    project_id: studio.id,
    copy_of: bugs.id,
    steps: [
      { ...triage, id: "studio-triage" },
      { ...status("Studio sign-off", "In review"), start: false },
      { ...done, id: "studio-done" },
    ],
  };
  const original = {
    ticket_types: [
      {
        id: "bug",
        name: "Bug",
        color: "red",
        icon: "bug",
        about: "",
        description: "",
        agent_id: null,
        instructions: "",
        workflow_id: bugs.id,
      },
    ],
    workflows: [bugs],
    follows: [
      {
        project_id: studio.id,
        ticket_type_id: "bug",
        workflow_id: bugs.id,
        choice: null,
      },
    ],
  };
  const local = {
    ...original,
    workflows: [bugs, copy],
    follows: [{ ...original.follows[0], workflow_id: copy.id }],
  };
  let current = local;
  bridge.answer = (command, args) => {
    if (command === "workflow_setup") return current;
    if (command === "workflow_counts") return { ticket_types: {}, steps: {} };
    if (command === "change_setup") {
      if (!(args.request as { basis?: string }).basis) {
        return {
          kind: "review",
          basis: "restore-empty-copy",
          affected_tickets: 0,
          requires_review: true,
          older_devices: [],
          inactive_devices: [],
          automations_paused: 0,
          mappings: [],
        };
      }
      current = original;
      return {
        kind: "applied",
        change: "restored",
        setup: current,
        affected_tickets: 0,
      };
    }
    if (command === "undo_setup") {
      current = local;
      return { setup: current, restored_tickets: 0, skipped_tickets: [] };
    }
    return undefined;
  };

  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow
          projects={[studio]}
          initialDestination={{ id: copy.id }}
        />
      </StatusLineRegion>
    </TestReads>,
  );
  const label = "Use the Workspace’s Bug Fixing";
  await user.click(await screen.findByRole("button", { name: label }));
  const review = await screen.findByRole("dialog", {
    name: "Use the Workspace’s Bug Fixing in Studio?",
  });
  expect(within(review).getByText(/Studio sign-off/)).toBeTruthy();
  expect(
    within(review).getByText(/Undo brings back Studio’s copy/),
  ).toBeTruthy();
  expect(
    within(review).getByText("No Agent starts because of this change."),
  ).toBeTruthy();
  await user.click(within(review).getByRole("button", { name: label }));
  expect(
    await screen.findByRole("button", { name: "Open Bug Fixing" }),
  ).toBeTruthy();
  await user.click(await screen.findByRole("button", { name: "Undo" }));
  expect(
    await screen.findByRole("button", { name: "Open Studio quality checks" }),
  ).toBeTruthy();
});

test("the graph and list edit the same outcome and Try follows the saved route without writing", async () => {
  const user = userEvent.setup();
  const outcome = {
    id: "request",
    name: "Changes requested",
    to: { kind: "step", id: "triage" },
  };
  const triage = {
    ...status("Needs triage", "Todo"),
    id: "triage",
    start: true,
    outcomes: [
      { id: "submit", name: "Submitted", to: { kind: "step", id: "review" } },
    ],
  };
  const review = {
    ...status("Review", "In review"),
    id: "review",
    start: false,
    outcomes: [outcome],
  };
  const done = { ...status("Done", "Done"), id: "done", start: false };
  const setup = {
    ticket_types: [],
    workflows: [
      {
        id: "bugs",
        name: "Bug Fixing",
        about: "",
        project_id: null,
        copy_of: null,
        steps: [triage, review, done],
      },
    ],
    routes: {
      triage: [
        {
          outcome: "submit",
          name: "Submitted",
          to: review,
          way: "on",
          instead: false,
        },
      ],
      review: [
        {
          outcome: "request",
          name: outcome.name,
          to: triage,
          way: "back",
          instead: false,
        },
      ],
    },
  };
  let current = setup;
  bridge.answer = (command, args) => {
    if (command === "workflow_setup") return current;
    if (command === "workflow_counts") return { ticket_types: {}, steps: {} };
    if (command === "change_setup") {
      const saves = args.request as {
        changes: Array<{ entries: { outcomes: Array<typeof outcome> } }>;
      };
      const outcomes = saves.changes[0]!.entries.outcomes;
      const savedReview = { ...review, outcomes };
      current = {
        ...setup,
        workflows: [
          { ...setup.workflows[0]!, steps: [triage, savedReview, done] },
        ],
        routes: {
          ...setup.routes,
          review: [{ ...setup.routes.review[0]!, name: outcomes[0]!.name }],
        },
      };
      return {
        kind: "applied",
        change: "edited",
        setup: current,
        affected_tickets: 0,
      };
    }
    if (command === "undo_setup") {
      current = setup;
      return { setup: current, restored_tickets: 0, skipped_tickets: [] };
    }
    return undefined;
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(
    await screen.findByRole("button", { name: "Open Bug Fixing" }),
  );
  await user.click(screen.getByRole("radio", { name: "Graph" }));
  const step = screen.getByRole("button", {
    name: "Review, In review, 0 tickets",
  });
  step.focus();
  await user.keyboard("{Enter}");
  const details = screen.getByRole("button", { name: /Name, kind and color/ });
  expect(details.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("textbox", { name: /^Name$/ })).toBeNull();
  expect(screen.getByRole("textbox", { name: "Outcome 1 name" })).toBeTruthy();

  step.focus();
  await user.keyboard("{F2}");
  expect(details.getAttribute("aria-expanded")).toBe("true");
  expect(document.activeElement).toBe(
    screen.getByRole("textbox", { name: /^Name$/ }),
  );
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("button", { name: "Close panel" })).toBeNull();
  expect(document.activeElement).toBe(step);

  for (const view of ["Graph", "List"]) {
    await user.click(screen.getByRole("radio", { name: view }));
    await user.click(
      screen.getByRole("button", {
        name: "Changes requested leads to Needs triage",
      }),
    );
    const input = screen.getByRole("textbox", { name: "Outcome 1 name" });
    await waitFor(() => expect(document.activeElement).toBe(input));
    await user.clear(input);
    await user.type(input, "Try again");
    await user.click(screen.getByRole("button", { name: "Save outcomes" }));
    await user.click(screen.getByRole("button", { name: "Close panel" }));
    expect(
      await screen.findByRole("button", {
        name: "Try again leads to Needs triage",
      }),
    ).toBeTruthy();
    await user.click(screen.getByRole("radio", { name: "Focus" }));
    await user.click(screen.getByRole("button", { name: "Review, 0 tickets" }));
    expect(
      screen.getByRole("button", { name: "Try again leads to Needs triage" }),
    ).toBeTruthy();
    await user.click(screen.getByRole("radio", { name: "Board" }));
    expect(
      screen.getByRole("button", { name: "Review, In review, 0 tickets" }),
    ).toBeTruthy();
    if (view === "Graph")
      await user.click(screen.getByRole("button", { name: "Undo" }));
  }
  const requests = bridge.calls
    .filter(([command]) => command === "change_setup")
    .map(([, args]) => args.request);
  expect(requests).toEqual([requests[0], requests[0]]);
  expect(requests[0]).toMatchObject({
    changes: [
      {
        kind: "save_step",
        id: "review",
        entries: { outcomes: [{ id: "request", name: "Try again" }] },
      },
    ],
  });
  await user.click(screen.getByRole("radio", { name: "Graph" }));
  const tryButton = screen.getByRole("button", { name: "Try it" });
  await user.click(tryButton);
  const active = () =>
    screen.getByRole("button", { current: "step" }).getAttribute("aria-label");
  expect(active()).toContain("Needs triage");
  const trial = within(
    screen.getByRole("complementary", { name: "Try Bug Fixing" }),
  );
  expect(trial.getByText("An example ticket")).toBeTruthy();
  const beforeTrial = bridge.calls.filter(([command]) =>
    /^(change_setup|create_ticket|decide_step|start_)/.test(command),
  );
  await user.click(
    trial.getByRole("button", { name: "Submitted leads to Review" }),
  );
  await user.click(
    trial.getByRole("button", { name: "Try again leads to Needs triage" }),
  );
  expect(trial.getByRole("status").textContent).toContain("Needs triage");
  expect(active()).toContain("Needs triage");
  await user.click(
    trial.getByRole("button", { name: "Submitted leads to Review" }),
  );
  await user.click(trial.getByRole("button", { name: "Start again" }));
  expect(active()).toContain("Needs triage");
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(tryButton);
  expect(screen.queryByRole("button", { current: "step" })).toBeNull();
  expect(
    bridge.calls.filter(([command]) =>
      /^(change_setup|create_ticket|decide_step|start_)/.test(command),
    ),
  ).toEqual(beforeTrial);
  expect(
    bridge.calls.filter(([command]) => command === "change_setup"),
  ).toHaveLength(2);
});

test("a step says what happens there, and a new description saves with the step", async () => {
  const user = userEvent.setup();
  const review = {
    ...status("Review", "In review"),
    id: "review",
    start: true,
    about: "Look at the evidence and decide.",
  };
  const setup = {
    ticket_types: [],
    workflows: [
      {
        id: "bugs",
        name: "Bug Fixing",
        about: "",
        project_id: null,
        copy_of: null,
        steps: [review],
      },
    ],
    routes: {},
  };
  bridge.answer = (command) => {
    if (command === "workflow_setup") return setup;
    if (command === "workflow_counts") return { ticket_types: {}, steps: {} };
    if (command === "change_setup")
      return {
        kind: "applied",
        change: "edited",
        setup,
        affected_tickets: 0,
      };
    return undefined;
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(
    await screen.findByRole("button", { name: "Open Bug Fixing" }),
  );
  await user.click(
    screen.getByRole("button", { name: "Review, In review, 0 tickets" }),
  );
  expect(screen.getByText("Look at the evidence and decide.")).toBeTruthy();
  await user.click(
    screen.getByRole("button", { name: /Name, kind and color/ }),
  );
  const description = screen.getByRole("textbox", { name: "Description" });
  await user.clear(description);
  await user.type(description, "Decide it.{Enter}");
  await waitFor(() =>
    expect(
      bridge.calls.find(([command]) => command === "change_setup")?.[1],
    ).toMatchObject({
      request: {
        changes: [
          {
            kind: "save_step",
            id: "review",
            entries: { about: "Decide it." },
          },
        ],
      },
    }),
  );
});

test("a workflow whose Agents still wait offers the yes, and no second way to switch on", async () => {
  const user = userEvent.setup();
  const fixing = {
    id: "bugs",
    name: "Bug Fixing",
    about: "",
    project_id: null,
    copy_of: null,
    steps: [
      {
        id: "fixing",
        name: "Fixing",
        kind: "In progress",
        color: "neutral",
        default: true,
        start: true,
        who: {
          kind: "agent",
          agent: "folio",
          starts: "by_itself",
          access: "read",
          asks_for: "edit",
        },
        outcomes: [],
        tickets: 0,
      },
    ],
  };
  bridge.answer = (command) => {
    if (command === "workspace_statuses") return statuses;
    if (command === "workflow_setup")
      return { ticket_types: [], workflows: [fixing], follows: [] };
    if (command === "workflow_counts") return { ticket_types: {}, steps: {} };
    if (command === "agents_questions")
      return [
        {
          workflow_id: "bugs",
          workflow: "Bug Fixing",
          basis: "shown",
          agents: [
            {
              agent_id: "folio",
              name: "Folio",
              access: "edit",
              by_itself: true,
            },
          ],
        },
      ];
    return undefined;
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(
    await screen.findByRole("button", { name: "Open Bug Fixing" }),
  );
  expect(await screen.findByText("Let the Agents start")).toBeTruthy();
  expect(screen.queryByText("No Agent starts by itself here.")).toBeNull();
});

test("steps that already have their access are only switched on, with no change to the workflow", async () => {
  const user = userEvent.setup();
  const fixing = {
    id: "bugs",
    name: "Bug Fixing",
    about: "",
    project_id: null,
    copy_of: null,
    steps: [
      {
        id: "fixing",
        name: "Fixing",
        kind: "In progress",
        color: "neutral",
        default: true,
        start: true,
        who: {
          kind: "agent",
          agent: "folio",
          starts: "by_itself",
          access: "edit",
        },
        outcomes: [],
        tickets: 0,
      },
    ],
  };
  bridge.answer = (command) => {
    if (command === "workspace_statuses") return statuses;
    if (command === "workflow_setup")
      return { ticket_types: [], workflows: [fixing], follows: [] };
    if (command === "workflow_counts") return { ticket_types: {}, steps: {} };
    if (command === "agents_questions") return [];
    if (command === "step_automations")
      return [
        {
          step_id: "fixing",
          step: "Fixing",
          workflow_id: "bugs",
          workflow: "Bug Fixing",
          agent: "folio",
          access: "edit",
          on: false,
          others: [],
        },
      ];
    return undefined;
  };
  render(
    <TestReads>
      <StatusLineRegion>
        <SettingsWorkflow projects={[]} />
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(
    await screen.findByRole("button", { name: "Open Bug Fixing" }),
  );
  await user.click(
    await screen.findByRole("button", { name: "Switch them on…" }),
  );
  await user.click(
    await screen.findByRole("button", { name: "Allow and switch on" }),
  );
  await waitFor(() =>
    expect(bridge.calls.filter(([name]) => name === "switch_steps")).toEqual([
      ["switch_steps", { steps: ["fixing"], on: true }],
    ]),
  );
  expect(bridge.calls.some(([name]) => name === "change_setup")).toBe(false);
});
