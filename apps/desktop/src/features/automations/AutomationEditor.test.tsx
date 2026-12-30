// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render as renderEditor,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import type { ReactElement } from "react";
import { AutomationsView } from "@/features/automations/AutomationsView";
import type {
  Automation,
  AutomationAgent,
  AutomationAgentSettings,
  AutomationDefinition,
  AutomationRun,
} from "@/features/automations/client";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { WorkspaceChangeProvider } from "@/lib/workspace-change";
import { TestReads } from "@/lib/workspace-reads/testing";
import type { Project } from "@/lib/api/client";
import { selectAutomationView } from "@/test/automation-navigation";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
window.DOMMatrixReadOnly = class {
  m22 = 1;
} as unknown as typeof DOMMatrixReadOnly;

const TRIAGE: AutomationAgent = {
  id: "agent-1",
  name: "Triage",
  harness: "claude-code",
  model: null,
  instructions: "",
  tools: {
    read_files: true,
    edit_files: false,
    run_commands: true,
    any_command: false,
    allowed_commands: ["npm test", "npm run lint"],
    use_web: false,
  },
  turn_limit: 40,
  time_limit_minutes: 20,
  used_by: [],
};
const runAgent = (id: string, agent: string | null, folder: string | null) => ({
  id,
  kind: "run_agent" as const,
  agent_id: agent,
  execution_folder: folder,
  on_failure: null,
});
const automation = (patch: Partial<Automation>): Automation => ({
  id: "automation-1",
  name: "",
  trigger: null,
  conditions: [],
  steps: [],
  enabled: false,
  arrived_off: false,
  problems: [],
  has_ticket: true,
  ...patch,
});

/** The fake Workspace, changed by the same commands the page sends. */
let automations: Automation[] = [];
let agents: AutomationAgent[] = [];
let runs: AutomationRun[] = [];
/** Every run, for the page's list of them. */
let allRuns: (AutomationRun & { automation_name: string })[] = [];
let projects: Project[] = [];
let agentSaveFails = false;
let assignmentFails = false;
let agentSaveWait: Promise<void> | undefined;
beforeEach(() => {
  automations = [];
  agents = [TRIAGE];
  runs = [];
  allRuns = [];
  projects = [];
  agentSaveFails = false;
  assignmentFails = false;
  agentSaveWait = undefined;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const { id, definition, enabled, settings } = (args ?? {}) as {
      id?: string;
      definition?: AutomationDefinition;
      enabled?: boolean;
      settings?: Partial<AutomationAgent>;
    };
    const change = (patch: Partial<Automation>) => {
      automations = automations.map((item) =>
        item.id === id ? { ...item, ...patch } : item,
      );
      return automations.find((item) => item.id === id);
    };
    switch (command) {
      case "automation_list":
        return automations;
      case "automation_run_list_all":
        return allRuns;
      case "automation_agent_list":
        return agents;
      case "automation_agent_connectors":
        return [];
      case "list_projects":
        return projects;
      case "automation_run_list":
        return runs;
      case "automation_create": {
        const created = automation({ id: `automation-${automations.length}` });
        automations = [created, ...automations];
        return created;
      }
      case "automation_update":
        if (assignmentFails) throw new Error("assignment failed");
        return change(definition ?? {});
      case "automation_set_enabled":
        return change({ enabled: enabled ?? false, arrived_off: false });
      case "automation_stop_and_turn_off":
        runs = runs.map((run) => ({ ...run, status: "needs_attention" }));
        return change({ enabled: false });
      case "automation_delete":
        automations = automations.filter((item) => item.id !== id);
        return null;
      case "automation_agent_defaults":
        return { ...TRIAGE, name: "" };
      case "automation_agent_create": {
        const agent = { ...TRIAGE, name: "", ...settings, id: "agent-new" };
        agents = [agent, ...agents];
        return agent;
      }
      case "automation_agent_update": {
        await agentSaveWait;
        if (agentSaveFails) throw new Error("write failed");
        agents = agents.map((item) =>
          item.id === id ? { ...item, ...settings } : item,
        );
        return agents.find((item) => item.id === id);
      }
      case "automation_agent_delete":
        agents = agents.filter((item) => item.id !== id);
        return null;
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });
});
afterEach(cleanup);

function render(editor: ReactElement) {
  return renderEditor(editor, { wrapper: TestReads });
}

const chat = createMockChatClient();
const open = async (stored: Automation[] = []) => {
  automations = stored;
  render(
    <ChatClientContext value={chat}>
      <AutomationsView />
    </ChatClientContext>,
  );
  await screen.findByRole("list", { name: "Automations" });
};
const openFirst = async (stored: Automation[]) => {
  await open(stored);
  const rows = screen.getByRole("list", { name: "Automations" });
  fireEvent.click((await within(rows).findAllByRole("button"))[0]!);
  return screen.findByRole("application", { name: "Steps" });
};
/** Opens the menu a button carries and chooses an item from it. */
const choose = async (button: HTMLElement, item: RegExp) => {
  fireEvent.keyDown(button, { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: item }));
};
const cardNames = (steps: HTMLElement) =>
  within(steps)
    .getAllByRole("button")
    .map((button) => button.getAttribute("aria-label"))
    .filter((name) => name && !/^Actions for |^Change what/.test(name));

test("a simple Automation is built from a trigger card and one +, each set up in the panel beside the canvas", async () => {
  chat.nextFolder = "C:\\code\\web-app";
  await open();
  fireEvent.click(
    screen.getAllByRole("button", { name: "New Automation" })[0]!,
  );
  const steps = await screen.findByRole("application", { name: "Steps" });

  // Nothing but the trigger card and one +.
  expect(cardNames(steps)).toEqual([
    "Trigger: Choose what starts it",
    "Add a step after Trigger: Choose what starts it",
  ]);
  expect(screen.queryByRole("complementary")).toBeNull();

  // The trigger is chosen from a menu on its card, then set up in the panel.
  await choose(
    within(steps).getByRole("button", { name: /^Trigger:/ }),
    /Tag added/,
  );
  const tagPanel = await screen.findByRole("complementary", {
    name: "When a tag is added",
  });
  fireEvent.change(within(tagPanel).getByRole("textbox", { name: "Tag" }), {
    target: { value: "Ready-For-Triage" },
  });
  await within(steps).findByRole("button", {
    name: "When a tag is added: ready-for-triage",
  });

  // The step kind is chosen from a menu on the +.
  await choose(
    within(steps).getByRole("button", { name: /^Add a step after/ }),
    /Run agent/,
  );
  const stepPanel = await screen.findByRole("complementary", {
    name: "Run agent",
  });
  fireEvent.keyDown(within(stepPanel).getByRole("button", { name: "Agent" }), {
    key: "Enter",
  });
  fireEvent.click(
    await screen.findByRole("menuitemradio", { name: /^Triage/ }),
  );
  // The panel says what the chosen agent may do.
  expect(
    await within(stepPanel).findByText(
      /Claude Code\. Can read files and run 2 commands, and use the ticketd command line\./,
    ),
  ).toBeTruthy();
  await choose(
    within(stepPanel).getByRole("button", { name: "Folder" }),
    /Choose a folder/,
  );

  await waitFor(() =>
    expect(automations[0]).toMatchObject({
      trigger: { kind: "tag_added", tag: "ready-for-triage" },
      steps: [
        {
          kind: "run_agent",
          agent_id: "agent-1",
          execution_folder: "C:\\code\\web-app",
        },
      ],
    }),
  );
  await waitFor(() =>
    expect(
      within(steps).getByRole("button", { name: /^Run agent: Triage, / })
        .textContent,
    ).toContain("Claude Code · in web-app"),
  );
  fireEvent.keyDown(
    within(stepPanel).getByRole("button", { name: "Agent: Triage" }),
    { key: "Enter" },
  );
  expect(
    await screen.findByRole("menuitemradio", {
      name: /^Triage/,
      checked: true,
    }),
  ).toBeTruthy();
});

test("Cancel closes the new agent sheet without creating or assigning an agent", async () => {
  const steps = await openFirst([
    automation({ steps: [runAgent("s1", null, null)] }),
  ]);
  fireEvent.click(
    within(steps).getByRole("button", {
      name: /^Run agent: Choose an agent, /,
    }),
  );
  const panel = await screen.findByRole("complementary", { name: "Run agent" });

  const picker = within(panel).getByRole("button", { name: "Agent" });
  picker.focus();
  await choose(picker, /New agent/);

  const form = await screen.findByRole("region", { name: "New agent" });
  const name = within(form).getByRole("textbox", { name: "Name" });
  expect(document.activeElement).toBe(name);
  fireEvent.change(name, {
    target: { value: "Discard this draft" },
  });
  fireEvent.click(within(form).getByRole("button", { name: "Cancel" }));
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Agent" })).toBeNull(),
  );
  await waitFor(() => expect(document.activeElement).toBe(picker));
  expect(sent("automation_agent_create")).toHaveLength(0);
  expect(sent("automation_update")).toHaveLength(0);
  expect(automations[0]?.steps[0]).toMatchObject({ agent_id: null });
});

test("Save creates the drafted agent once and assignment Retry uses that agent", async () => {
  const steps = await openFirst([
    automation({ steps: [runAgent("s1", null, null)] }),
  ]);
  fireEvent.click(
    within(steps).getByRole("button", {
      name: /^Run agent: Choose an agent, /,
    }),
  );
  const panel = await screen.findByRole("complementary", { name: "Run agent" });
  await choose(
    within(panel).getByRole("button", { name: "Agent" }),
    /New agent/,
  );
  const form = await screen.findByRole("region", { name: "New agent" });
  fireEvent.change(within(form).getByRole("textbox", { name: "Name" }), {
    target: { value: "Filed as Triage" },
  });
  assignmentFails = true;
  fireEvent.click(within(form).getByRole("button", { name: "Save" }));

  const retry = await screen.findByRole("button", { name: "Retry" });
  expect(automations[0]?.steps[0]).toMatchObject({ agent_id: null });
  expect(agents.find((agent) => agent.id === "agent-new")?.name).toBe(
    "Filed as Triage",
  );
  assignmentFails = false;
  fireEvent.click(retry);
  await waitFor(() =>
    expect(automations[0]?.steps[0]).toMatchObject({ agent_id: "agent-new" }),
  );
  expect(sent("automation_agent_create")).toHaveLength(1);
});

test("a Run agent step says when its agent's harness cannot run on this computer, and can still be switched on", async () => {
  chat.setHarnesses([
    { id: "claude-code", name: "Claude Code", status: "not_installed" },
    { id: "codex", name: "Codex", status: "ready" },
  ]);
  try {
    const steps = await openFirst([
      automation({
        trigger: { kind: "tag_added", tag: "bug" },
        steps: [runAgent("s1", "agent-1", "C:\\code\\web-app")],
      }),
    ]);
    fireEvent.click(
      within(steps).getByRole("button", { name: /^Run agent: Triage, / }),
    );
    const panel = await screen.findByRole("complementary", {
      name: "Run agent",
    });
    expect(
      await within(panel).findByText(
        "Claude Code is not installed on this computer, so this step cannot run here.",
      ),
    ).toBeTruthy();
    expect(
      (screen.getByRole("switch", { name: /^On/ }) as HTMLButtonElement)
        .disabled,
    ).toBe(false);
  } finally {
    chat.setHarnesses([
      { id: "claude-code", name: "Claude Code", status: "ready" },
      { id: "codex", name: "Codex", status: "ready" },
    ]);
  }
});

test("a Run agent step keeps its harness warning and offers Retry when a re-check fails", async () => {
  chat.setHarnesses([
    { id: "claude-code", name: "Claude Code", status: "not_installed" },
    { id: "codex", name: "Codex", status: "ready" },
  ]);
  const originalHarnesses = chat.harnesses;
  try {
    const steps = await openFirst([
      automation({
        trigger: { kind: "tag_added", tag: "bug" },
        steps: [runAgent("s1", "agent-1", "C:\\code\\web-app")],
      }),
    ]);
    fireEvent.click(
      within(steps).getByRole("button", { name: /^Run agent: Triage, / }),
    );
    const panel = await screen.findByRole("complementary", {
      name: "Run agent",
    });
    expect(
      await within(panel).findByText(
        "Claude Code is not installed on this computer, so this step cannot run here.",
      ),
    ).toBeTruthy();
    fireEvent.click(within(panel).getByRole("button", { name: "Close panel" }));

    chat.harnesses = () => Promise.reject(new Error("probe failed"));
    fireEvent.click(
      within(steps).getByRole("button", { name: /^Run agent: Triage, / }),
    );
    const reopened = await screen.findByRole("complementary", {
      name: "Run agent",
    });
    const alert = await within(reopened).findByRole("alert");
    expect(alert.textContent).toContain("Couldn't check again");
    expect(
      within(reopened).getByText(
        "Claude Code is not installed on this computer, so this step cannot run here.",
      ),
    ).toBeTruthy();

    chat.harnesses = originalHarnesses;
    chat.setHarnesses([
      { id: "claude-code", name: "Claude Code", status: "ready" },
      { id: "codex", name: "Codex", status: "ready" },
    ]);
    fireEvent.click(within(alert).getByRole("button", { name: "Retry" }));
    await waitFor(() =>
      expect(
        within(reopened).queryByText(
          "Claude Code is not installed on this computer, so this step cannot run here.",
        ),
      ).toBeNull(),
    );
    expect(within(reopened).queryByText("Couldn't check again")).toBeNull();
  } finally {
    chat.harnesses = originalHarnesses;
    chat.setHarnesses([
      { id: "claude-code", name: "Claude Code", status: "ready" },
      { id: "codex", name: "Codex", status: "ready" },
    ]);
  }
});

test("the + on a line is in the Tab order between the two cards it joins, and the path ends with a +", async () => {
  const steps = await openFirst([
    automation({
      trigger: { kind: "tag_added", tag: "ready-for-triage" },
      steps: [runAgent("s1", "agent-1", "C:\\code\\web-app")],
    }),
  ]);

  expect(cardNames(steps)).toEqual([
    "When a tag is added: ready-for-triage",
    "Add a step after When a tag is added: ready-for-triage",
    "Run agent: Triage, step 1 of 1",
    "Add a step after Run agent: Triage",
  ]);
  // Every one is a real button, reached by Tab.
  for (const button of within(steps).getAllByRole("button"))
    expect(button.tabIndex).toBe(0);
});

test("an unfinished step says what it needs and the Automation cannot be switched on; a finished one can", async () => {
  const steps = await openFirst([
    automation({
      name: "Unfinished",
      trigger: { kind: "tag_added", tag: "ready-for-triage" },
      steps: [runAgent("s1", null, null)],
      problems: [{ step_id: "s1", message: "Needs an agent and a folder" }],
    }),
    automation({
      id: "automation-2",
      name: "Finished",
      trigger: { kind: "tag_added", tag: "ready-for-triage" },
      steps: [runAgent("s2", "agent-1", "C:\\code")],
    }),
  ]);

  expect(
    within(steps).getByRole("button", { name: /^Run agent: Choose an agent, / })
      .textContent,
  ).toContain("Needs an agent and a folder");
  // The whole reason, where the card cuts it short.
  expect(
    within(steps)
      .getByRole("button", { name: /^Run agent: Choose an agent, / })
      .getAttribute("title"),
  ).toBe("Needs an agent and a folder");
  expect(screen.getByText("1 step left")).toBeTruthy();
  const off = screen.getByRole("switch", {
    name: "On for this desktop",
  }) as HTMLButtonElement;
  expect(off.disabled).toBe(true);

  fireEvent.click(screen.getByRole("button", { name: /Finished/ }));
  await screen.findByRole("heading", { name: "Finished" });
  expect(screen.queryByText(/left$/)).toBeNull();
  fireEvent.click(screen.getByRole("switch", { name: "On for this desktop" }));

  await waitFor(() => expect(automations[1]?.enabled).toBe(true));
  await waitFor(() =>
    expect(
      screen
        .getByRole("switch", { name: "On for this desktop" })
        .getAttribute("aria-checked"),
    ).toBe("true"),
  );
});

const run = (patch: Partial<AutomationRun>): AutomationRun => ({
  id: "run-1",
  automation_id: "a2",
  status: "running",
  reason: null,
  needs_you: false,
  answer: null,
  automation_deleted: false,
  ticket: { id: "t1", reference: "T-ZB7", title: "Fix login" },
  created_at: "2026-11-14T09:00:00.000Z",
  ...patch,
});
const onSwitch = () =>
  screen.getByRole("switch", { name: "On for this desktop" });
const openRunning = async (active: AutomationRun[]) => {
  await openFirst([
    automation({
      name: "Triage",
      trigger: { kind: "tag_added", tag: "ready-for-triage" },
      steps: [runAgent("s1", "agent-1", "C:\\code")],
      enabled: true,
    }),
  ]);
  runs = active;
  fireEvent.click(onSwitch());
};
const sent = (command: string) =>
  vi.mocked(invoke).mock.calls.filter(([name]) => name === command);

test("switching off with no run in progress turns the Automation off without asking", async () => {
  await openRunning([run({ status: "completed" })]);

  await waitFor(() => expect(automations[0]?.enabled).toBe(false));
  expect(screen.queryByRole("menu")).toBeNull();
});

test("switching off mid-run asks, with turning off after the run finishes as the first choice", async () => {
  await openRunning([run({})]);

  const menu = await screen.findByRole("menu", { name: "Turn off" });
  expect(menu.textContent).toContain("A run is in progress");
  const menuItems = within(menu).getAllByRole("menuitem");
  expect(menuItems.map((item) => item.textContent)).toEqual([
    "Turn off after it finishesThe run on T-ZB7 completes; no new runs start",
    "Keep it on",
    "Stop it and turn offThe run ends now as Needs attention",
  ]);
  for (const item of menuItems) {
    expect(item.querySelector("svg[aria-hidden='true']")).not.toBeNull();
  }
  // Nothing has changed while the question is open.
  expect(automations[0]?.enabled).toBe(true);

  fireEvent.click(
    within(menu).getByRole("menuitem", { name: /Turn off after it finishes/ }),
  );

  await waitFor(() => expect(automations[0]?.enabled).toBe(false));
  expect(sent("automation_stop_and_turn_off")).toEqual([]);
  expect(runs[0]?.status).toBe("running");
});

test("Stop it and turn off ends the run and turns the Automation off", async () => {
  await openRunning([run({}), run({ id: "run-2", status: "queued" })]);

  const menu = await screen.findByRole("menu", { name: "Turn off" });
  expect(menu.textContent).toContain("2 runs are in progress");
  fireEvent.click(
    within(menu).getByRole("menuitem", { name: /Stop them and turn off/ }),
  );

  await waitFor(() => expect(automations[0]?.enabled).toBe(false));
  expect(sent("automation_stop_and_turn_off")).toEqual([
    ["automation_stop_and_turn_off", { id: "automation-1" }],
  ]);
  expect(sent("automation_set_enabled")).toEqual([]);
  await waitFor(() =>
    expect(onSwitch().getAttribute("aria-checked")).toBe("false"),
  );
});

test("Keep it on leaves the Automation on and its run going", async () => {
  await openRunning([run({})]);

  fireEvent.click(await screen.findByRole("menuitem", { name: "Keep it on" }));

  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  expect(automations[0]?.enabled).toBe(true);
  expect(sent("automation_set_enabled")).toEqual([]);
  expect(sent("automation_stop_and_turn_off")).toEqual([]);
  expect(onSwitch().getAttribute("aria-checked")).toBe("true");
});

test("a list row shows the name, On or Off, and the tag that starts it; a row that is off is muted", async () => {
  await open([
    automation({
      name: "Triage new tickets",
      trigger: { kind: "tag_added", tag: "ready-for-triage" },
      enabled: true,
    }),
    automation({ id: "automation-2" }),
  ]);

  const [on, off] = within(
    screen.getByRole("list", { name: "Automations" }),
  ).getAllByRole("button");
  expect(on?.textContent).toBe("Triage new ticketsready-for-triageOn");
  expect(on?.hasAttribute("data-off")).toBe(false);
  expect(off?.textContent).toBe("New Automationno trigger yetOff");
  expect(off?.hasAttribute("data-off")).toBe(true);
});

test("an Automation is renamed and deleted from its menu, and a step is deleted from its own", async () => {
  const steps = await openFirst([
    automation({
      name: "Triage",
      trigger: { kind: "tag_added", tag: "ready-for-triage" },
      steps: [runAgent("s1", "agent-1", "C:\\code")],
    }),
  ]);
  const actions = () =>
    screen.getByRole("button", { name: "Automation actions" });

  await choose(actions(), /Rename/);
  const rename = await screen.findByRole("dialog");
  fireEvent.change(within(rename).getByRole("textbox", { name: "Name" }), {
    target: { value: "Triage new tickets" },
  });
  fireEvent.click(within(rename).getByRole("button", { name: "Rename" }));
  await waitFor(() => expect(automations[0]?.name).toBe("Triage new tickets"));
  await screen.findByRole("heading", { name: "Triage new tickets" });

  await choose(
    within(steps).getByRole("button", { name: /^Actions for / }),
    /Delete step/,
  );
  fireEvent.click(
    within(await screen.findByRole("dialog")).getByRole("button", {
      name: "Delete",
    }),
  );
  await waitFor(() => expect(automations[0]?.steps).toEqual([]));
  expect(
    within(steps).queryByRole("button", { name: /^Run agent: Triage, / }),
  ).toBeNull();

  await choose(actions(), /Delete/);
  fireEvent.click(
    within(await screen.findByRole("dialog")).getByRole("button", {
      name: "Delete",
    }),
  );
  await waitFor(() => expect(automations).toEqual([]));
  await waitFor(() =>
    expect(screen.queryByRole("application", { name: "Steps" })).toBeNull(),
  );
});

test("an Automation synced from another desktop is off here until it is turned on here", async () => {
  await openFirst([
    automation({
      name: "Weekly summary",
      trigger: { kind: "tag_added", tag: "summary" },
      steps: [runAgent("s1", "agent-1", "C:\\code\\web-app")],
      arrived_off: true,
    }),
    automation({ id: "automation-2", name: "Made here" }),
  ]);

  // The list says why it is off; one made on this desktop is only "Off".
  const rows = within(screen.getByRole("list", { name: "Automations" }));
  expect(
    rows.getByRole("button", { name: /Weekly summary/ }).textContent,
  ).toContain("Off on this desktop");
  expect(
    rows.getByRole("button", { name: /Made here/ }).textContent,
  ).not.toContain("Off on this desktop");

  const bar = screen.getByRole("status");
  expect(bar.textContent).toContain("Off on this desktop");
  fireEvent.click(within(bar).getByRole("button", { name: "Turn on here" }));

  await waitFor(() => expect(automations[0]?.enabled).toBe(true));
  await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
  expect(
    screen
      .getByRole("switch", { name: "On for this desktop" })
      .getAttribute("aria-checked"),
  ).toBe("true");
});

test("an agent used by a step cannot be deleted, and its Delete button names the Automation", async () => {
  agents = [{ ...TRIAGE, used_by: ["Triage new tickets"] }];
  await open();
  await selectAutomationView("Agents");
  fireEvent.click(await screen.findByRole("button", { name: /Triage/ }));
  const form = await screen.findByRole("region", { name: "Triage" });

  expect(
    within(form).queryByRole("button", { name: "Agent actions" }),
  ).toBeNull();
  const button = within(form).getByRole("button", { name: "Delete…" });
  expect(button.getAttribute("aria-disabled")).toBe("true");
  expect(button.getAttribute("aria-description")).toBe(
    "Used by Triage new tickets. Change that step first.",
  );
  fireEvent.click(button);
  expect(screen.queryByRole("dialog")).toBeNull();
});

const TRIAGE_TAGGED = automation({
  name: "Triage new tickets",
  trigger: { kind: "tag_added", tag: "ready-for-triage" },
  steps: [runAgent("step-1", "agent-1", "C:\\code\\web-app")],
  enabled: true,
});

test("the Runs view lists the Automation's runs by day, each with its ticket, status and time", async () => {
  const ago = (ms: number) => new Date(Date.now() - ms).toISOString();
  runs = [
    {
      id: "run-2",
      automation_id: "automation-1",
      status: "needs_attention",
      reason: "The agent reached its limit of 40 turns before finishing.",
      needs_you: true,
      answer: null,
      automation_deleted: false,
      ticket: { id: "t-2", reference: "T-ZB8", title: "Login form flickers" },
      created_at: ago(0),
    },
    {
      id: "run-1",
      automation_id: "automation-1",
      status: "completed",
      reason: null,
      needs_you: false,
      answer: null,
      automation_deleted: false,
      ticket: { id: "t-1", reference: "T-ZB4", title: "Add a logout endpoint" },
      created_at: ago(5 * 86_400_000),
    },
  ];
  await openFirst([TRIAGE_TAGGED]);

  // The Automation's Steps/Runs control opens its history.
  fireEvent.click(screen.getByRole("radio", { name: "Runs" }));

  const today = await screen.findByRole("list", { name: "Runs, Today" });
  expect(screen.queryByRole("application", { name: "Steps" })).toBeNull();
  expect(within(today).getAllByRole("listitem")).toHaveLength(1);
  const latest = within(today).getByRole("listitem");
  expect(latest.textContent).toContain("T-ZB8 Login form flickers");
  expect(latest.textContent).toContain("Needs attention");
  expect(latest.textContent).toContain(
    "The agent reached its limit of 40 turns before finishing.",
  );
  expect(within(latest).getByText("now")).toBeTruthy();

  // The older run sits under its own day.
  const lists = screen.getAllByRole("list", { name: /^Runs, / });
  expect(lists).toHaveLength(2);
  expect(lists[1]!.textContent).toContain("T-ZB4 Add a logout endpoint");
  expect(lists[1]!.textContent).toContain("Completed");

  // Back to the flow.
  fireEvent.click(screen.getByRole("radio", { name: "Steps" }));
  await screen.findByRole("application", { name: "Steps" });
});

test("an Automation that has not run yet says so", async () => {
  await openFirst([TRIAGE_TAGGED]);

  // The Automation's Steps/Runs control opens its history.
  fireEvent.click(screen.getByRole("radio", { name: "Runs" }));

  await screen.findByText("No runs yet");
  expect(
    screen.getByText(
      "It runs the next time a ticket is tagged ready-for-triage.",
    ),
  ).toBeTruthy();
});

test("Esc closes a step's panel and returns to the step, and Delete on the step asks before removing it with what is on its paths", async () => {
  const steps = await openFirst([
    automation({
      trigger: { kind: "tag_added", tag: "ready-for-triage" },
      steps: [
        {
          ...runAgent("s1", "agent-1", "C:\\code"),
          on_failure: [runAgent("s2", "agent-1", "C:\\code")],
        },
      ],
    }),
  ]);
  const card = within(steps).getAllByRole("button", {
    name: /^Run agent: Triage, /,
  })[0]!;

  // Enter on a card is a click on it: the panel opens and takes focus.
  fireEvent.click(card);
  const panel = await screen.findByRole("complementary", { name: "Run agent" });
  expect(document.activeElement).toBe(panel);
  // Enter again, from the card, goes back into the panel that is open.
  card.focus();
  fireEvent.click(card);
  expect(document.activeElement).toBe(panel);
  // The step is selected while its panel is open: Delete asks there too.
  fireEvent.keyDown(panel, { key: "Delete" });
  fireEvent.click(
    within(
      await screen.findByRole("dialog", { name: "Delete step?" }),
    ).getByRole("button", { name: "Cancel" }),
  );
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  fireEvent.keyDown(panel, { key: "Escape" });
  expect(screen.queryByRole("complementary")).toBeNull();
  expect(document.activeElement).toBe(card);

  fireEvent.keyDown(card, { key: "Delete" });
  const dialog = await screen.findByRole("dialog", { name: "Delete step?" });
  expect(dialog.getAttribute("data-size")).toBe("sm");
  // Nothing goes until the person says so.
  expect(automations[0]?.steps).toHaveLength(1);
  fireEvent.click(within(dialog).getByRole("button", { name: "Delete" }));
  await waitFor(() => expect(automations[0]?.steps).toEqual([]));
});

test("deleting an Automation with a run in progress says the run is ended", async () => {
  await openRunning([]);
  await waitFor(() => expect(automations[0]?.enabled).toBe(false));
  runs = [run({})];

  await choose(
    screen.getByRole("button", { name: "Automation actions" }),
    /Delete/,
  );

  const dialog = await screen.findByRole("dialog", {
    name: "Delete Automation?",
  });
  expect(dialog.getAttribute("data-size")).toBe("sm");
  expect(dialog.textContent).toContain("The run on T-ZB7 is ended now.");
});

test("the Runs switch of an Automation has the attention dot while one of its runs needs the person", async () => {
  allRuns = [
    {
      ...run({ automation_id: "automation-1", status: "needs_attention" }),
      needs_you: true,
      automation_name: "Triage",
    },
  ];
  await openFirst([
    automation({ name: "Triage", trigger: { kind: "by_hand" } }),
  ]);

  const show = screen.getAllByRole("radiogroup", { name: "Show" }).at(-1)!;
  expect(
    within(show).getByRole("radio", { name: "Runs , a run needs you" }),
  ).toBeTruthy();
});

test("a Run agent step's folder can be one of the projects' folders, or any folder", async () => {
  projects = [
    {
      id: "p1",
      name: "web-app",
      path: "\\\\?\\C:\\code\\web-app",
      // As the core gives it, with the verbatim prefix it is shown without.
      paths: ["\\\\?\\C:\\code\\web-app"],
    },
  ];
  await openFirst([
    automation({
      trigger: { kind: "tag_added", tag: "ready-for-triage" },
      steps: [runAgent("s1", "agent-1", null)],
    }),
  ]);
  fireEvent.click(screen.getByRole("button", { name: /^Run agent: Triage/ }));
  const panel = await screen.findByRole("complementary", { name: "Run agent" });

  const folder = within(panel).getByRole("button", { name: "Folder" });
  fireEvent.keyDown(folder, { key: "Enter" });
  const menu = await screen.findByRole("menu");
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["web-appC:\\code\\web-app", "Choose a folder…"]);
  fireEvent.click(within(menu).getByRole("menuitem", { name: /^web-app/ }));

  await waitFor(() =>
    expect(automations[0]?.steps).toMatchObject([
      { execution_folder: "C:\\code\\web-app" },
    ]),
  );
});

test("one Esc closes a step's panel from its Close button, though the button's tooltip takes the key too", async () => {
  await openFirst([
    automation({
      trigger: { kind: "tag_added", tag: "ready-for-triage" },
      steps: [runAgent("s1", "agent-1", null)],
    }),
  ]);
  fireEvent.click(screen.getByRole("button", { name: /^Run agent: Triage/ }));
  const panel = await screen.findByRole("complementary", { name: "Run agent" });
  const close = within(panel).getByRole("button", { name: "Close panel" });
  // As an open tooltip does: it handles Escape and marks it handled.
  close.addEventListener("keydown", (event) => event.preventDefault());

  fireEvent.keyDown(close, { key: "Escape" });

  await waitFor(() => expect(screen.queryByRole("complementary")).toBeNull());
});

test("an open Automation refreshes Project choices and keeps its saved archived condition", async () => {
  projects = [
    {
      id: "existing",
      name: "Existing",
      path: "/existing",
      paths: ["/existing"],
    },
    { id: "other", name: "Other", path: "/other", paths: ["/other"] },
  ];
  automations = [
    automation({
      name: "Triage",
      trigger: { kind: "status_changed", to: "Done", from: null },
      conditions: [{ kind: "project", any_of: ["existing"] }],
    }),
  ];
  const page = (version: number) => (
    <WorkspaceChangeProvider value={version}>
      <ChatClientContext value={chat}>
        <AutomationsView />
      </ChatClientContext>
    </WorkspaceChangeProvider>
  );
  const { rerender } = render(page(0));
  const rows = await screen.findByRole("list", { name: "Automations" });
  fireEvent.click((await within(rows).findAllByRole("button"))[0]!);
  const steps = await screen.findByRole("application", { name: "Steps" });
  fireEvent.click(
    within(steps).getByRole("button", {
      name: "When the status changes: To Done",
    }),
  );
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Project is: Existing" }),
    { key: "Enter" },
  );
  expect(
    await screen.findByRole("menuitemcheckbox", { name: "Other" }),
  ).toBeTruthy();

  projects = projects.map((item) => ({ ...item, archived: true }));
  rerender(page(1));
  const saved = await screen.findByRole("menuitemcheckbox", {
    name: "Existing (archived)",
  });
  expect(saved.getAttribute("aria-checked")).toBe("true");
  expect(screen.queryByRole("menuitemcheckbox", { name: /^Other/ })).toBeNull();
  expect(automations[0]?.conditions).toEqual([
    { kind: "project", any_of: ["existing"] },
  ]);
});

test("editing an existing agent in the right-edge Sheet puts Delete bottom-left and Cancel/Save bottom-right", async () => {
  const steps = await openFirst([
    automation({ steps: [runAgent("s1", "agent-1", "C:\\code\\web-app")] }),
  ]);
  fireEvent.click(
    within(steps).getByRole("button", { name: /^Run agent: Triage, / }),
  );
  const panel = await screen.findByRole("complementary", { name: "Run agent" });
  fireEvent.click(within(panel).getByRole("button", { name: "Edit agent" }));

  const dialog = await screen.findByRole("dialog", { name: "Agent" });
  const form = within(dialog).getByRole("region", { name: "Triage" });
  // No one-item overflow menu in the Sheet header.
  expect(
    within(form).queryByRole("button", { name: "Agent actions" }),
  ).toBeNull();

  const footer = dialog.querySelector('[data-slot="sheet-footer"]');
  expect(footer).not.toBeNull();
  const deleteButton = within(
    footer!.querySelector('[data-slot="sheet-footer-leading"]') as HTMLElement,
  ).getByRole("button", { name: "Delete" });
  expect(deleteButton.getAttribute("data-variant")).toBe("ghost-destructive");
  const trailing = footer!.querySelector(
    '[data-slot="sheet-footer-trailing"]',
  ) as HTMLElement;
  const cancelButton = within(trailing).getByRole("button", { name: "Cancel" });
  const saveButton = within(trailing).getByRole("button", { name: "Save" });

  // Cancel discards buffered edits without saving.
  fireEvent.change(within(form).getByRole("textbox", { name: "Name" }), {
    target: { value: "Renamed draft" },
  });
  expect(sent("automation_agent_update")).toHaveLength(0);
  fireEvent.click(cancelButton);
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Agent" })).toBeNull(),
  );
  expect(sent("automation_agent_update")).toHaveLength(0);

  // Reopen, edit, and Save persists the buffered edits and closes the Sheet.
  fireEvent.click(within(panel).getByRole("button", { name: "Edit agent" }));
  const reopened = await screen.findByRole("dialog", { name: "Agent" });
  fireEvent.change(within(reopened).getByRole("textbox", { name: "Name" }), {
    target: { value: "Triage v2" },
  });
  expect(sent("automation_agent_update")).toHaveLength(0);
  fireEvent.click(within(reopened).getByRole("button", { name: "Save" }));
  await waitFor(() =>
    expect(agents.find((item) => item.id === "agent-1")?.name).toBe(
      "Triage v2",
    ),
  );
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Agent" })).toBeNull(),
  );
  expect(saveButton).toBeTruthy();
});

test("reverting an agent sheet edit keeps an incoming change unresolved until the person chooses", async () => {
  agents = [{ ...TRIAGE, instructions: "Original instructions" }];
  automations = [automation({ steps: [runAgent("s1", "agent-1", null)] })];
  const page = (version: number) => (
    <WorkspaceChangeProvider value={version}>
      <ChatClientContext value={chat}>
        <AutomationsView />
      </ChatClientContext>
    </WorkspaceChangeProvider>
  );
  const { rerender } = render(page(0));
  const rows = await screen.findByRole("list", { name: "Automations" });
  fireEvent.click((await within(rows).findAllByRole("button"))[0]!);
  const steps = await screen.findByRole("application", { name: "Steps" });
  fireEvent.click(
    within(steps).getByRole("button", { name: /^Run agent: Triage, / }),
  );
  const panel = await screen.findByRole("complementary", { name: "Run agent" });
  fireEvent.click(within(panel).getByRole("button", { name: "Edit agent" }));
  const drawer = await screen.findByRole("dialog", { name: "Agent" });
  const name = within(drawer).getByRole("textbox", { name: "Name" });
  fireEvent.change(name, { target: { value: "Temporary name" } });

  agents = [{ ...TRIAGE, instructions: "Updated elsewhere" }];
  rerender(page(1));
  const useThatVersion = await within(drawer).findByRole("button", {
    name: "Use that version",
  });
  fireEvent.change(name, { target: { value: "Triage" } });
  const save = within(drawer).getByRole("button", { name: "Save" });
  expect(within(drawer).getByText("Changed somewhere else")).toBeTruthy();
  expect(save).toHaveProperty("disabled", true);
  expect(sent("automation_agent_update")).toHaveLength(0);

  fireEvent.click(useThatVersion);
  expect(
    within(drawer).getByRole("textbox", { name: /^Instructions/ }),
  ).toHaveProperty("value", "Updated elsewhere");
  fireEvent.change(name, { target: { value: "Triage v2" } });
  fireEvent.click(save);
  await waitFor(() =>
    expect(agents[0]).toMatchObject({
      name: "Triage v2",
      instructions: "Updated elsewhere",
    }),
  );
});

test("a failed agent sheet save keeps the draft and offers retry within the sheet", async () => {
  const steps = await openFirst([
    automation({ steps: [runAgent("s1", "agent-1", null)] }),
  ]);
  fireEvent.click(
    within(steps).getByRole("button", { name: /^Run agent: Triage, / }),
  );
  const panel = await screen.findByRole("complementary", { name: "Run agent" });
  fireEvent.click(within(panel).getByRole("button", { name: "Edit agent" }));

  const drawer = await screen.findByRole("dialog", { name: "Agent" });
  const name = within(drawer).getByRole("textbox", { name: "Name" });
  fireEvent.change(name, { target: { value: "Renamed draft" } });
  agentSaveFails = true;
  fireEvent.click(within(drawer).getByRole("button", { name: "Save" }));
  const failure = await within(drawer).findByRole("alert");
  expect(failure.textContent).toContain("save the agent");
  expect(name).toHaveProperty("value", "Renamed draft");
  expect(agents[0]?.name).toBe("Triage");

  agentSaveFails = false;
  fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Agent" })).toBeNull(),
  );
  expect(agents[0]?.name).toBe("Renamed draft");
});

test("finishing an earlier save keeps a reopened agent sheet and its new draft", async () => {
  const steps = await openFirst([
    automation({ steps: [runAgent("s1", "agent-1", null)] }),
  ]);
  fireEvent.click(
    within(steps).getByRole("button", { name: /^Run agent: Triage, / }),
  );
  const panel = await screen.findByRole("complementary", { name: "Run agent" });
  const edit = within(panel).getByRole("button", { name: "Edit agent" });
  fireEvent.click(edit);
  const first = await screen.findByRole("dialog", { name: "Agent" });
  fireEvent.change(within(first).getByRole("textbox", { name: "Name" }), {
    target: { value: "First saved name" },
  });
  let finishSave: () => void = () => {};
  agentSaveWait = new Promise<void>((resolve) => {
    finishSave = resolve;
  });
  fireEvent.click(within(first).getByRole("button", { name: "Save" }));
  fireEvent.click(within(first).getByRole("button", { name: "Close agent" }));
  await waitFor(() =>
    expect(screen.queryByRole("dialog", { name: "Agent" })).toBeNull(),
  );

  fireEvent.click(edit);
  const second = await screen.findByRole("dialog", { name: "Agent" });
  const draft = within(second).getByRole("textbox", { name: "Name" });
  fireEvent.change(draft, { target: { value: "New unsaved draft" } });
  await act(async () => finishSave());
  expect(screen.getByRole("dialog", { name: "Agent" })).toBe(second);
  expect(draft).toHaveProperty("value", "New unsaved draft");
});

test("Escape closes the agent deletion confirmation before the sheet and restores each opener’s focus", async () => {
  const steps = await openFirst([
    automation({ steps: [runAgent("s1", "agent-1", null)] }),
  ]);
  fireEvent.click(
    within(steps).getByRole("button", { name: /^Run agent: Triage, / }),
  );
  const panel = await screen.findByRole("complementary", { name: "Run agent" });
  const edit = within(panel).getByRole("button", { name: "Edit agent" });
  edit.focus();
  fireEvent.click(edit);

  const drawer = await screen.findByRole("dialog", { name: "Agent" });
  const remove = within(drawer).getByRole("button", { name: "Delete" });
  remove.focus();
  fireEvent.click(remove);
  const confirmation = await screen.findByRole("dialog", {
    name: "Delete agent?",
  });
  const cancel = within(confirmation).getByRole("button", { name: "Cancel" });
  expect(document.activeElement).toBe(cancel);

  fireEvent.keyDown(cancel, { key: "Escape" });
  await waitFor(() => expect(document.activeElement).toBe(remove));
  expect(screen.queryByRole("dialog", { name: "Delete agent?" })).toBeNull();
  expect(screen.getByRole("dialog", { name: "Agent" })).toBe(drawer);
  expect(sent("automation_agent_delete")).toHaveLength(0);

  fireEvent.keyDown(remove, { key: "Escape" });
  await waitFor(() => expect(document.activeElement).toBe(edit));
  expect(screen.queryByRole("dialog", { name: "Agent" })).toBeNull();
});

test("a new agent opened in the right-edge Sheet omits Delete and shows Cancel and Save", async () => {
  const steps = await openFirst([
    automation({ steps: [runAgent("s1", null, null)] }),
  ]);
  fireEvent.click(
    within(steps).getByRole("button", {
      name: /^Run agent: Choose an agent, /,
    }),
  );
  const panel = await screen.findByRole("complementary", { name: "Run agent" });
  await choose(
    within(panel).getByRole("button", { name: "Agent" }),
    /New agent/,
  );

  const dialog = await screen.findByRole("dialog", { name: "Agent" });
  expect(within(dialog).queryByRole("button", { name: "Delete" })).toBeNull();
  expect(within(dialog).getByRole("button", { name: "Cancel" })).toBeTruthy();
  expect(within(dialog).getByRole("button", { name: "Save" })).toHaveProperty(
    "disabled",
    true,
  );
});

test("Loading agent settings waits 300 ms before appearing when creating an agent", async () => {
  const steps = await openFirst([
    automation({ steps: [runAgent("s1", null, null)] }),
  ]);
  fireEvent.click(
    within(steps).getByRole("button", {
      name: /^Run agent: Choose an agent, /,
    }),
  );
  const panel = await screen.findByRole("complementary", { name: "Run agent" });

  let resolveDefaults!: (settings: AutomationAgentSettings) => void;
  const defaults = new Promise<AutomationAgentSettings>((resolve) => {
    resolveDefaults = resolve;
  });
  const baseInvoke = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "automation_agent_defaults") return defaults;
    return baseInvoke(command, args);
  });

  vi.useFakeTimers();
  try {
    fireEvent.keyDown(within(panel).getByRole("button", { name: "Agent" }), {
      key: "Enter",
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.click(screen.getByRole("menuitem", { name: /New agent/ }));
    const dialog = screen.getByRole("dialog", { name: "Agent" });
    act(() => void vi.advanceTimersByTime(299));
    expect(within(dialog).queryByText("Loading agent settings…")).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    expect(within(dialog).getByText("Loading agent settings…")).toBeTruthy();

    await act(async () => {
      resolveDefaults({
        name: "",
        harness: "claude-code",
        model: null,
        instructions: "",
        tools: TRIAGE.tools,
        turn_limit: 40,
        time_limit_minutes: 20,
      });
    });
    expect(within(dialog).queryByText("Loading agent settings…")).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});
