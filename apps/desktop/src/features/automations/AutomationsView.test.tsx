// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render as renderView,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import type { ReactElement } from "react";
import { AutomationsView } from "@/features/automations/AutomationsView";
import type {
  Automation,
  AutomationAgent,
  ListedRun,
} from "@/features/automations/client";
import { RunNavigation } from "@/features/automations/navigation";
import {
  ChatClientContext,
  type HarnessSnapshot,
} from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import type { ProjectStatusColumn } from "@/lib/api/client";
import { WorkspaceChangeProvider } from "@/lib/workspace-change";
import { TestReads } from "@/lib/workspace-reads/testing";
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

const DEFAULTS = {
  name: "",
  harness: "claude-code",
  model: null,
  instructions: "",
  tools: {
    read_files: true,
    edit_files: false,
    run_commands: false,
    any_command: false,
    allowed_commands: [],
    use_web: false,
  },
  turn_limit: 40,
  time_limit_minutes: 20,
} as const;

/** The agents the fake Workspace holds, changed by the same commands the page sends. */
let stored: AutomationAgent[] = [];
let automations: Automation[] = [];
let runs: ListedRun[] = [];
let steps: unknown[] = [];
let workspaceStatuses: ProjectStatusColumn[] = [];
/** While set, the fake Workspace refuses to read a run with it. */
let runUnreadable: string | null = null;
/** While set, the fake Workspace refuses to save an agent with it. */
let agentUnsavable: string | null = null;
/** While set, a save of an agent waits for it before it is answered. */
let agentSaveHeld: Promise<void> | null = null;
/** While set, only a save of an agent with this model is refused. */
let agentUnsavableModel: string | null = null;
beforeEach(() => {
  stored = [];
  automations = [];
  runs = [];
  steps = [];
  workspaceStatuses = [];
  runUnreadable = null;
  agentUnsavable = null;
  agentSaveHeld = null;
  agentUnsavableModel = null;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const { id, settings, example } = (args ?? {}) as {
      id?: string;
      settings?: AutomationAgent;
      example?: string;
    };
    const add = (created: Automation) => {
      automations = [created, ...automations];
      return created;
    };
    switch (command) {
      case "workspace_status_columns":
        return workspaceStatuses;
      case "list_projects":
        return [];
      case "automation_list":
        return automations;
      case "automation_run_list_all":
        return runs;
      case "step_automations":
        return steps;
      case "automation_run_list_for_step":
        return [];
      case "switch_steps":
        return null;
      case "automation_run_get":
        if (runUnreadable) throw new Error(runUnreadable);
        return {
          ...runs.find((run) => run.id === id),
          definition: { name: "", trigger: null, conditions: [], steps: [] },
          started_at: null,
          ended_at: null,
          steps: [],
        };
      case "automation_create_example":
        return add({
          ...TRIAGE,
          id: "example-1",
          name: `Example ${example}`,
          steps: [
            {
              id: "step-1",
              kind: "run_agent",
              agent_id: null,
              execution_folder: null,
            },
          ],
          problems: [
            { step_id: "step-1", message: "Needs an agent and a folder" },
          ],
        });
      case "automation_create":
        return add({ ...TRIAGE, id: "new-1", name: "", trigger: null });
      case "automation_duplicate":
        return add({ ...TRIAGE, id: "copy-1", name: `${TRIAGE.name} copy` });
      case "automation_agent_list":
        return stored;
      case "automation_agent_connectors":
        return [];
      case "automation_agent_create": {
        const agent = { id: `agent-${stored.length + 1}`, ...DEFAULTS };
        stored = [agent as unknown as AutomationAgent, ...stored];
        return agent;
      }
      case "automation_agent_update": {
        // Refused or not as things stood when it was sent.
        const refused =
          agentUnsavableModel === null ||
          settings?.model === agentUnsavableModel
            ? agentUnsavable
            : null;
        if (agentSaveHeld) await agentSaveHeld;
        if (refused) throw new Error(refused);
        const agent = { ...settings, id } as AutomationAgent;
        stored = stored.map((item) => (item.id === id ? agent : item));
        return agent;
      }
      case "automation_agent_delete":
        stored = stored.filter((item) => item.id !== id);
        return null;
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });
});
afterEach(cleanup);

function render(view: ReactElement) {
  return renderView(view, { wrapper: TestReads });
}

const TRIAGE: Automation = {
  id: "automation-1",
  name: "Triage new tickets",
  trigger: { kind: "tag_added", tag: "ready-for-triage" },
  conditions: [],
  steps: [],
  enabled: false,
  arrived_off: false,
  problems: [],
  has_ticket: true,
};
const listed = (
  id: string,
  status: ListedRun["status"],
  title: string,
): ListedRun => ({
  id,
  automation_id: TRIAGE.id,
  automation_name: TRIAGE.name,
  status,
  reason: null,
  needs_you: status === "needs_attention",
  answer: null,
  automation_deleted: false,
  ticket: { id, reference: `T-${id}`, title },
  created_at: new Date().toISOString(),
});
const show = () =>
  render(
    <ChatClientContext value={createMockChatClient()}>
      <AutomationsView />
    </ChatClientContext>,
  );

/**
 * Shows the page under a Workspace change count and answers with what moves
 * it, as the poll does when something changed: the page then reads again.
 */
const showChanging = () => {
  const page = (version: number) => (
    <WorkspaceChangeProvider value={version}>
      <ChatClientContext value={createMockChatClient()}>
        <AutomationsView />
      </ChatClientContext>
    </WorkspaceChangeProvider>
  );
  const { rerender } = render(page(0));
  let version = 0;
  return () => act(() => rerender(page(++version)));
};

const open = async (
  harnesses = createMockChatClient(),
  agents: AutomationAgent[] = [],
) => {
  stored = agents;
  render(
    <ChatClientContext value={harnesses}>
      <AutomationsView />
    </ChatClientContext>,
  );
  await selectAutomationView("Agents");
  await screen.findByRole("list", { name: "Agents" });
};

test("the Agents list starts empty, explains what an agent is, and New agent opens one with the defaults", async () => {
  await open();
  expect(
    screen.getByText(
      "An agent supplies the instructions and tools for an Automation step.",
    ),
  ).toBeTruthy();

  fireEvent.click(screen.getAllByRole("button", { name: "New agent" })[0]!);

  const form = await screen.findByRole("region", { name: "New agent" });
  const field = (name: string) =>
    within(form).getByRole("textbox", {
      name: new RegExp(`^${name}`),
    }) as HTMLInputElement;
  expect(field("Name").value).toBe("");
  expect(
    within(form)
      .getByRole("radio", { name: /Claude Code/ })
      .getAttribute("aria-checked"),
  ).toBe("true");
  expect(
    (
      within(form).getByRole("spinbutton", {
        name: "Turns",
      }) as HTMLInputElement
    ).value,
  ).toBe("40");
  expect(
    (
      within(form).getByRole("spinbutton", {
        name: "Minutes",
      }) as HTMLInputElement
    ).value,
  ).toBe("20");
  expect(
    within(form)
      .getByRole("switch", { name: "Read files" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  expect(within(form).getByText("ticketd command line")).toBeTruthy();
  expect(within(form).getByText("Always allowed")).toBeTruthy();
  expect(
    within(screen.getByRole("list", { name: "Agents" })).getByRole("button", {
      name: /New agent/,
    }),
  ).toBeTruthy();
});

test("a harness that is not installed says so and cannot be chosen", async () => {
  const client = createMockChatClient({
    harnesses: [
      { id: "claude-code", name: "Claude Code", status: "ready" },
      { id: "codex", name: "Codex", status: "not_installed" },
    ],
  });
  await open(client, [
    { id: "a1", ...DEFAULTS, name: "Triage" } as unknown as AutomationAgent,
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));

  const codex = (await screen.findByRole("radio", {
    name: /Codex/,
  })) as HTMLButtonElement;
  await waitFor(() => expect(codex.textContent).toContain("Not installed"));
  expect(codex.disabled).toBe(true);
  expect(
    screen.getByRole("radio", { name: /Claude Code/ }).textContent,
  ).toContain("Ready");
  fireEvent.click(codex);
  expect(stored[0]?.harness).toBe("claude-code");
});

test("an incompatible harness gives the host's reason in the agent editor, the one the Chat picker shows", async () => {
  const reason =
    "Found Codex 0.162.1 at `codex.exe`. ticketd needs Codex 0.163.0 or newer (run `codex update`).";
  const client = createMockChatClient({
    harnesses: [
      { id: "claude-code", name: "Claude Code", status: "ready" },
      { id: "codex", name: "Codex", status: "incompatible", message: reason },
    ],
  });
  await open(client, [
    { id: "a1", ...DEFAULTS, name: "Triage" } as unknown as AutomationAgent,
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));

  expect(await screen.findByText(reason)).toBeTruthy();
  expect(screen.queryByText(/cannot run on this computer/)).toBeNull();
});

test("an edit is saved as it is made and shows in the list", async () => {
  await open(undefined, [
    { id: "a1", ...DEFAULTS, name: "Triage" } as unknown as AutomationAgent,
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));
  const form = await screen.findByRole("region", { name: "Triage" });

  fireEvent.change(within(form).getByRole("textbox", { name: "Name" }), {
    target: { value: "Verifier" },
  });
  fireEvent.click(within(form).getByRole("switch", { name: "Run commands" }));
  fireEvent.change(
    within(form).getByRole("textbox", { name: "Allowed commands" }),
    { target: { value: "npm test\nnpm run lint\n" } },
  );
  const turns = within(form).getByRole("spinbutton", { name: "Turns" });
  fireEvent.change(turns, { target: { value: "12" } });
  fireEvent.blur(turns);

  await waitFor(() =>
    expect(stored[0]).toMatchObject({
      id: "a1",
      name: "Verifier",
      turn_limit: 12,
      tools: {
        run_commands: true,
        any_command: false,
        allowed_commands: ["npm test", "npm run lint"],
      },
    }),
  );
  expect(
    within(screen.getByRole("list", { name: "Agents" })).getByRole("button", {
      name: /Verifier/,
    }),
  ).toBeTruthy();
});

test("a limit outside its range is not saved and says why under the field, until the field is left", async () => {
  await open(undefined, [
    { id: "a1", ...DEFAULTS, name: "Triage" } as unknown as AutomationAgent,
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));
  const form = await screen.findByRole("region", { name: "Triage" });
  const turns = within(form).getByRole("spinbutton", { name: "Turns" });
  const minutes = within(form).getByRole("spinbutton", { name: "Minutes" });

  for (const [field, typed, note] of [
    [
      turns,
      "99999999999",
      "A whole number from 1 to 500. Until then, 40 is kept.",
    ],
    [turns, "0", "A whole number from 1 to 500. Until then, 40 is kept."],
    [turns, "1.5", "A whole number from 1 to 500. Until then, 40 is kept."],
    [minutes, "241", "A whole number from 1 to 240. Until then, 20 is kept."],
  ] as const) {
    fireEvent.change(field, { target: { value: typed } });
    expect(field.getAttribute("aria-invalid")).toBe("true");
    expect(within(form).getByRole("alert").textContent).toBe(note);
    fireEvent.blur(field);
    expect(within(form).queryByRole("alert")).toBeNull();
  }
  expect(invoke).not.toHaveBeenCalledWith(
    "automation_agent_update",
    expect.anything(),
  );

  fireEvent.change(turns, { target: { value: "500" } });
  fireEvent.blur(turns);
  await waitFor(() => expect(stored[0]).toMatchObject({ turn_limit: 500 }));
});

test("a limit is saved when it is finished, not as each digit is typed", async () => {
  await open(undefined, [
    { id: "a1", ...DEFAULTS, name: "Triage" } as unknown as AutomationAgent,
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));
  const form = await screen.findByRole("region", { name: "Triage" });
  const turns = within(form).getByRole("spinbutton", {
    name: "Turns",
  }) as HTMLInputElement;
  const saves = () =>
    vi
      .mocked(invoke)
      .mock.calls.filter(([command]) => command === "automation_agent_update");

  // 501 is typed on the way through 5 and 50, both limits in their own right.
  for (const typed of ["5", "50", "501"])
    fireEvent.change(turns, { target: { value: typed } });
  fireEvent.blur(turns);
  expect(saves()).toHaveLength(0);
  expect(turns.value).toBe("40");

  // Enter finishes it as leaving the field does.
  fireEvent.change(turns, { target: { value: "12" } });
  fireEvent.change(turns, { target: { value: "120" } });
  fireEvent.keyDown(turns, { key: "Enter" });
  await waitFor(() => expect(stored[0]).toMatchObject({ turn_limit: 120 }));
  expect(saves()).toHaveLength(1);

  // Typed just before the form closes, it is still kept.
  const minutes = within(form).getByRole("spinbutton", { name: "Minutes" });
  fireEvent.change(minutes, { target: { value: "30" } });
  fireEvent.click(within(form).getByRole("button", { name: "Close agent" }));
  await waitFor(() =>
    expect(stored[0]).toMatchObject({ time_limit_minutes: 30 }),
  );
});

test("switching the harness clears a model typed for the other one", async () => {
  await open(undefined, [
    {
      id: "a1",
      ...DEFAULTS,
      name: "Triage",
      model: "claude-sonnet-4-5",
    } as unknown as AutomationAgent,
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));
  const form = await screen.findByRole("region", { name: "Triage" });
  const model = within(form).getByRole("textbox", {
    name: /Model/,
  }) as HTMLInputElement;
  expect(model.value).toBe("claude-sonnet-4-5");

  fireEvent.click(within(form).getByRole("radio", { name: /Codex/ }));

  expect(model.value).toBe("");
  await waitFor(() =>
    expect(stored[0]).toMatchObject({ harness: "codex", model: null }),
  );
});

test("deleting an agent uses a direct destructive button, asks first, then removes it from the list", async () => {
  await open(undefined, [
    { id: "a1", ...DEFAULTS, name: "Triage" } as unknown as AutomationAgent,
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));
  const form = await screen.findByRole("region", { name: "Triage" });

  expect(
    within(form).queryByRole("button", { name: "Agent actions" }),
  ).toBeNull();
  fireEvent.click(within(form).getByRole("button", { name: "Delete…" }));
  expect(stored).toHaveLength(1);
  fireEvent.click(
    within(screen.getByRole("dialog")).getByRole("button", { name: "Delete" }),
  );

  await waitFor(() => expect(stored).toHaveLength(0));
  await waitFor(() =>
    expect(screen.queryByRole("region", { name: "Triage" })).toBeNull(),
  );
  expect(screen.getByText("No agents yet")).toBeTruthy();
});

test("cancelling or dismissing the agent delete dialog returns focus to the Delete button", async () => {
  await open(undefined, [
    { id: "a1", ...DEFAULTS, name: "Triage" } as unknown as AutomationAgent,
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));
  const form = await screen.findByRole("region", { name: "Triage" });
  const del = within(form).getByRole("button", { name: "Delete…" });

  for (const close of ["Cancel", "Escape"]) {
    del.focus();
    fireEvent.click(del);
    const dialog = await screen.findByRole("dialog");
    if (close === "Cancel")
      fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    else fireEvent.keyDown(dialog, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await waitFor(() => expect(document.activeElement).toBe(del));
  }
  expect(stored).toHaveLength(1);
});

test("switching from a command list to Codex turns commands off until the person explicitly enables any command", async () => {
  const catalog = await createMockChatClient().harnessCatalog();
  catalog.push({
    id: "fixture-harness",
    name: "Fixture Harness",
    mark_id: "fixture-mark",
    supports_profiles: false,
    editing_agent_aliases: [],
    unattended: null,
    permissions: [],
  });
  await open(createMockChatClient({ catalog }), [
    {
      id: "a1",
      ...DEFAULTS,
      name: "Triage",
      tools: {
        ...DEFAULTS.tools,
        read_files: false,
        run_commands: true,
        allowed_commands: ["npm test"],
      },
    } as unknown as AutomationAgent,
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));
  const form = await screen.findByRole("region", { name: "Triage" });
  const control = (role: "switch" | "spinbutton", name: string) =>
    within(form).getByRole(role, { name }) as HTMLButtonElement;
  expect(
    within(form).queryByRole("radio", { name: /Fixture Harness/ }),
  ).toBeNull();

  expect(
    within(form).getByRole("textbox", { name: "Allowed commands" }),
  ).toHaveProperty("value", "npm test");
  fireEvent.click(within(form).getByRole("radio", { name: /Codex/ }));
  await waitFor(() =>
    expect(stored[0]).toMatchObject({
      harness: "codex",
      tools: { run_commands: false, any_command: false },
    }),
  );

  // Every switch is the agent's own, and none is locked.
  for (const [name, on] of [
    ["Read files", "false"],
    ["Edit files", "false"],
    ["Run commands", "false"],
    ["Use the web", "false"],
  ] as const) {
    expect(control("switch", name).getAttribute("aria-checked")).toBe(on);
    expect(control("switch", name).disabled).toBe(false);
  }
  expect(within(form).queryByText("Always on with Codex")).toBeNull();
  expect(within(form).getByText("Needs Run commands")).toBeTruthy();
  expect(within(form).getByText("Any command")).toBeTruthy();
  // Turning Run commands on offers no list: Codex has none.
  fireEvent.click(control("switch", "Run commands"));
  await waitFor(() =>
    expect(stored[0]?.tools).toMatchObject({
      run_commands: true,
      any_command: true,
      allowed_commands: ["npm test"],
    }),
  );
  expect(
    within(form).queryByRole("textbox", { name: "Allowed commands" }),
  ).toBeNull();
  // The note says what Codex does with the switches and what stays the person's.
  expect(
    within(form).getByText(
      "With Run commands on, Codex can read any file you can. Your global AGENTS.md, personal skills and “always allow” rules still apply.",
    ),
  ).toBeTruthy();
  // Turns has no effect with Codex, so the field is not shown.
  expect(within(form).queryByRole("spinbutton", { name: "Turns" })).toBeNull();
  expect(within(form).queryByText("Not applied with Codex")).toBeNull();
  expect(control("spinbutton", "Minutes").disabled).toBe(false);

  fireEvent.click(within(form).getByRole("radio", { name: /Claude Code/ }));

  expect(control("switch", "Run commands").getAttribute("aria-checked")).toBe(
    "true",
  );
  expect(
    within(form).getByRole("radio", { name: "Any command" }).ariaChecked,
  ).toBe("true");
  expect(within(form).queryByText(/Codex can read any file/)).toBeNull();
  expect(control("spinbutton", "Turns").disabled).toBe(false);
  await waitFor(() => expect(stored[0]?.harness).toBe("claude-code"));

  fireEvent.click(within(form).getByRole("radio", { name: "Only these" }));
  expect(
    within(form).getByRole("textbox", { name: "Allowed commands" }),
  ).toHaveProperty("value", "npm test");

  fireEvent.click(within(form).getByRole("radio", { name: /Codex/ }));
  await waitFor(() => expect(stored[0]?.harness).toBe("codex"));
  expect(control("switch", "Run commands").getAttribute("aria-checked")).toBe(
    "false",
  );
});

test("the open agent editor can retry a failed harness catalog load and choose a harness", async () => {
  const client = createMockChatClient();
  const catalog = await client.harnessCatalog();
  let fail = () => {};
  const firstLoad = new Promise<typeof catalog>((_, reject) => {
    fail = () => reject(new Error("test catalog request failed"));
  });
  let finishRetry = () => {};
  const secondLoad = new Promise<typeof catalog>((resolve) => {
    finishRetry = () => resolve(catalog);
  });
  client.harnessCatalog = vi
    .fn(client.harnessCatalog)
    .mockReturnValueOnce(firstLoad)
    .mockReturnValueOnce(secondLoad);

  await open(client, [
    {
      ...DEFAULTS,
      id: "a1",
      name: "Triage",
      tools: { ...DEFAULTS.tools, allowed_commands: [] },
      used_by: [],
    },
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));
  const form = within(await screen.findByRole("region", { name: "Triage" }));
  expect(form.queryByRole("radio", { name: /Codex/ })).toBeNull();

  await act(async () => fail());
  const failure = form.getByRole("alert");
  expect(failure.textContent).toContain("Couldn't load harness choices");
  expect(client.harnessCatalog).toHaveBeenCalledTimes(1);

  vi.useFakeTimers();
  try {
    fireEvent.click(within(failure).getByRole("button", { name: "Retry" }));
    act(() => void vi.advanceTimersByTime(299));
    expect(form.queryByText("Loading harness choices…")).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    expect(form.getByRole("status").textContent).toContain(
      "Loading harness choices…",
    );
    await act(async () => finishRetry());
  } finally {
    vi.useRealTimers();
  }

  expect(form.queryByRole("alert")).toBeNull();
  expect(form.getByRole("radio", { name: /Claude Code/ })).toBeTruthy();
  fireEvent.click(form.getByRole("radio", { name: /Codex/ }));
  await waitFor(() => expect(stored[0]?.harness).toBe("codex"));
  expect(client.harnessCatalog).toHaveBeenCalledTimes(2);
});

test("an existing agent can turn commands off while its capability loads and explicitly enable them once it is known", async () => {
  const client = createMockChatClient();
  const catalog = await client.harnessCatalog();
  let answer = () => {};
  const pending = new Promise<void>((resolve) => (answer = resolve));
  client.harnessCatalog = async () => {
    await pending;
    return catalog;
  };
  await open(client, [
    {
      ...DEFAULTS,
      id: "a1",
      name: "Triage",
      harness: "codex",
      tools: { ...DEFAULTS.tools, run_commands: true, allowed_commands: [] },
      used_by: [],
    },
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));
  const form = await screen.findByRole("region", { name: "Triage" });
  const commands = within(form).getByRole("switch", { name: "Run commands" });
  expect(commands).toHaveProperty("disabled", false);

  fireEvent.click(commands);
  await waitFor(() => expect(stored[0]?.tools.run_commands).toBe(false));
  expect(commands).toHaveProperty("disabled", true);

  await act(async () => answer());
  expect(commands).toHaveProperty("disabled", false);
  fireEvent.click(commands);
  await waitFor(() =>
    expect(stored[0]?.tools).toMatchObject({
      run_commands: true,
      any_command: true,
    }),
  );
});

test("the Runs view lists every run under Now, Needs you and Earlier, naming its Automation, and opens the one chosen", async () => {
  automations = [TRIAGE];
  runs = [
    listed("3", "running", "Show the wait time"),
    listed("2", "needs_attention", "Login flickers"),
    listed("1", "completed", "Rate-limit logins"),
  ];
  show();

  // The closed title menu says a run needs the person before Runs is opened.
  await screen.findByRole("button", { name: /Automations.*a run needs you/ });
  fireEvent.keyDown(
    screen.getByRole("button", { name: /Automations.*a run needs you/ }),
    { key: "Enter" },
  );
  const runsOption = await screen.findByRole("menuitemradio", {
    name: /Runs.*a run needs you/,
  });
  fireEvent.click(runsOption);

  const group = (name: string) =>
    screen.getByRole("list", { name: `Runs, ${name}` }).textContent;
  expect(group("Now")).toContain("Show the wait time");
  expect(group("Needs you")).toContain("Login flickers");
  expect(group("Needs you")).toContain("Triage new tickets");
  expect(group("Earlier")).toContain("Rate-limit logins");

  fireEvent.click(screen.getByRole("button", { name: /Login flickers/ }));

  const heading = await screen.findByRole("heading", { name: /›\s*T-2/ });
  expect(heading.textContent).toContain("Triage new tickets");
});

test("the Runs view shows loading rows until the runs have been read", async () => {
  automations = [TRIAGE];
  const answer = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation((command, args) =>
    command === "automation_run_list_all"
      ? new Promise(() => {})
      : answer(command, args),
  );
  show();
  await selectAutomationView("Runs");

  expect(screen.getByRole("status", { name: "Loading runs" })).toBeTruthy();
});

test("a run the person dismissed is listed under Earlier and leaves the Runs tab unmarked", async () => {
  runs = [
    {
      ...listed("1", "needs_attention", "Rate-limit logins"),
      needs_you: false,
    },
  ];
  show();
  await selectAutomationView("Runs");

  await screen.findByRole("list", { name: "Runs, Earlier" });
  expect(
    screen.getByRole("button", { name: /^Runs/ }).textContent,
  ).not.toContain("needs you");
});

test("the empty page offers New Automation and three examples, and choosing one opens it with what it still needs", async () => {
  show();

  const examples = await screen.findByRole("group", {
    name: "Start from an example",
  });
  expect(
    within(examples)
      .getAllByRole("button")
      .map((button) => button.textContent),
  ).toEqual([
    expect.stringContaining("Triage tagged tickets"),
    expect.stringContaining("Verify what is ready for testing"),
    expect.stringContaining("Weekly summary"),
  ]);
  expect(
    screen.getAllByRole("button", { name: "New Automation" }),
  ).toHaveLength(1);
  expect(
    within(
      screen.getByRole("region", { name: "No Automation open" }),
    ).getByRole("group", { name: "Start from an example" }),
  ).toBe(examples);
  const list = screen.getByRole("region", { name: "Automation list" });
  // The number is the whole of its Count (so it crossfades); the word for
  // screen readers follows it.
  expect(within(list).getByText("0").textContent).toBe("0");
  expect(
    list.querySelector('[data-slot="pane-header"]')?.textContent,
  ).toContain("0 automations");
  expect(within(list).getByText("No Automations yet")).toBeTruthy();
  expect(screen.getByRole("separator", { name: "Resize list" })).toBeTruthy();

  fireEvent.click(
    within(examples).getByRole("button", { name: /Weekly summary/ }),
  );

  await screen.findByRole("heading", { name: "Example weekly_summary" });
  expect(
    await within(screen.getByRole("application", { name: "Steps" })).findByText(
      "Needs an agent and a folder",
    ),
  ).toBeTruthy();
  expect(
    (
      screen.getByRole("switch", {
        name: "On for this desktop",
      }) as HTMLButtonElement
    ).disabled,
  ).toBe(true);
});

test("Duplicate in an Automation’s menu makes a copy and opens it", async () => {
  automations = [TRIAGE];
  show();
  fireEvent.click(
    await screen.findByRole("button", { name: /Triage new tickets/ }),
  );
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Automation actions" }),
    { key: "Enter" },
  );

  fireEvent.click(await screen.findByRole("menuitem", { name: "Duplicate" }));

  await screen.findByRole("heading", { name: "Triage new tickets copy" });
  expect(
    within(screen.getByRole("list", { name: "Automations" })).getAllByRole(
      "button",
    ),
  ).toHaveLength(2);
});

test("a run chosen in the Runs view goes through the page's run navigation and opens beside the list", async () => {
  runs = [listed("2", "needs_attention", "Login flickers")];
  const navigate = vi.fn();
  const page = (openRun: { id: string; key: number } | null) => (
    <RunNavigation value={navigate}>
      <ChatClientContext value={createMockChatClient()}>
        <AutomationsView openRun={openRun} />
      </ChatClientContext>
    </RunNavigation>
  );
  const { rerender } = render(page(null));
  await selectAutomationView("Runs");

  fireEvent.click(
    await screen.findByRole("button", { name: /Login flickers/ }),
  );
  expect(navigate).toHaveBeenCalledWith("2");
  rerender(page({ id: "2", key: 1 }));

  await screen.findByRole("heading", { name: /›\s*T-2/ });
  expect(screen.getByRole("region", { name: "Run list" })).toBeTruthy();
});

test("a list row says how the Automation's latest run stands, and Off for one that is off", async () => {
  automations = [
    { ...TRIAGE, enabled: true },
    { ...TRIAGE, id: "automation-2", name: "Weekly summary" },
  ];
  // Newest first, both of the first Automation.
  runs = [
    listed("2", "needs_attention", "Login flickers"),
    listed("1", "completed", "Fix the footer"),
  ];
  show();

  const rows = await screen.findByRole("list", { name: "Automations" });
  await waitFor(() =>
    expect(within(rows).getAllByRole("button")[0]?.textContent).toContain(
      "Needs attention",
    ),
  );
  const [on, off] = within(rows).getAllByRole("button");
  expect(on?.querySelector(".chat-row-time")?.textContent).not.toBe("");
  expect(off?.querySelector(".chat-row-sub")?.textContent).toMatch(/Off$/);
});

test("the Automation library moves focus without opening and returns it after closing", async () => {
  const user = userEvent.setup();
  automations = [
    { ...TRIAGE, name: "Route tickets for review" },
    { ...TRIAGE, id: "release", name: "Verify a release" },
  ];
  show();

  const route = await screen.findByRole("button", { name: /^Route tickets/ });
  const release = screen.getByRole("button", { name: /^Verify a release/ });
  route.focus();
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(release);
  expect(release.getAttribute("aria-current")).toBeNull();
  await user.keyboard("{Enter}");
  expect(release.getAttribute("aria-current")).toBe("true");

  await user.click(screen.getByRole("button", { name: "Close Automation" }));
  expect(document.activeElement).toBe(release);
  await user.keyboard("k");
  expect(document.activeElement).toBe(route);
});

test("the Automation library says why a draft is off before it is opened", async () => {
  automations = [
    {
      ...TRIAGE,
      problems: [{ step_id: "review", message: "Choose an agent" }],
    },
  ];
  show();

  const row = await screen.findByRole("button", {
    name: /^Triage new tickets/,
  });
  expect(within(row).getByText("Needs setup")).toBeTruthy();
  expect(within(row).getByText("ready-for-triage")).toBeTruthy();
});

test("a run asked for from elsewhere is opened once, and one whose Automation was deleted opens among all runs", async () => {
  // The run's Automation is not in the list: it was deleted.
  runs = [listed("2", "needs_attention", "Login flickers")];
  const opened = vi.fn();
  render(
    <ChatClientContext value={createMockChatClient()}>
      <AutomationsView openRun={{ id: "2", key: 1 }} onRunOpened={opened} />
    </ChatClientContext>,
  );

  await screen.findByRole("heading", { name: /›\s*T-2/ });
  expect(screen.getByRole("region", { name: "Run list" })).toBeTruthy();
  // The asker is told, so it forgets the run and a later visit shows the list.
  await waitFor(() => expect(opened).toHaveBeenCalledTimes(1));
});

test("a switch that fails says so on the page until it is dismissed, not in the list alone", async () => {
  automations = [TRIAGE];
  show();
  fireEvent.click(
    await screen.findByRole("button", { name: /Triage new tickets/ }),
  );

  // The fake Workspace refuses to switch anything on.
  fireEvent.click(
    await screen.findByRole("switch", { name: "On for this desktop" }),
  );

  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("It could not be switched on.");
  // Above both panes, so it shows whichever one is on screen.
  expect(alert.closest(".ticket-list")).toBeNull();
  fireEvent.click(within(alert).getByRole("button", { name: "Dismiss" }));
  expect(screen.queryByRole("alert")).toBeNull();
});

test("a read of the open run that fails says so only until that read works again", async () => {
  automations = [TRIAGE];
  runs = [listed("2", "needs_attention", "Login flickers")];
  const workspaceChanged = showChanging();
  await selectAutomationView("Runs");
  fireEvent.click(
    await screen.findByRole("button", { name: /Login flickers/ }),
  );
  await screen.findByRole("heading", { name: /›\s*T-2/ });

  // The Workspace changes while it is busy: the run cannot be read this once.
  runUnreadable = "the workspace is busy";
  workspaceChanged();
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("the workspace is busy");

  // The next change reads it: nothing is wrong any more, so nothing says so.
  runUnreadable = null;
  workspaceChanged();
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(screen.getByRole("heading", { name: /›\s*T-2/ })).toBeTruthy();
});

test("Run commands allows only the commands listed unless Any command is chosen", async () => {
  await open(createMockChatClient(), [
    {
      ...DEFAULTS,
      id: "agent-1",
      name: "Triage",
      tools: { ...DEFAULTS.tools, run_commands: true },
      used_by: [],
    } as unknown as AutomationAgent,
  ]);
  fireEvent.click(await screen.findByRole("button", { name: /Triage/ }));
  const form = await screen.findByRole("region", { name: "Triage" });
  // An empty list is not "any command": the list is there to fill in.
  expect(
    within(form).getByRole("textbox", { name: "Allowed commands" }),
  ).toBeTruthy();
  // #387 3B1: what Claude Code is held to, as the bridge enforces it.
  expect(form.textContent).toContain(
    "Claude Code may still run shell commands that only read in the step’s folder",
  );
  expect(form.textContent).toContain("Only in the step’s folder");
  expect(form.textContent).toContain(
    "commands are not kept to the step’s folder",
  );

  fireEvent.click(within(form).getByRole("radio", { name: "Any command" }));

  await waitFor(() =>
    expect(stored[0]?.tools).toMatchObject({
      run_commands: true,
      any_command: true,
    }),
  );
  expect(
    within(form).queryByRole("textbox", { name: "Allowed commands" }),
  ).toBeNull();
});

const ANY_COMMAND = {
  ...DEFAULTS,
  id: "a1",
  name: "Triage",
  tools: { ...DEFAULTS.tools, run_commands: true, any_command: true },
  used_by: [],
} as unknown as AutomationAgent;

/** Opens the one agent the fake Workspace holds; answers with its form. */
const openAgent = async () => {
  await selectAutomationView("Agents");
  fireEvent.click(await screen.findByRole("button", { name: /Triage/ }));
  return screen.findByRole("region", { name: "Triage" });
};

test("an agent changed elsewhere is taken by the open form, so the next edit does not put the old one back", async () => {
  stored = [ANY_COMMAND];
  const workspaceChanged = showChanging();
  const form = await openAgent();

  // Another desktop narrows it to one command and lowers a limit; sync brings that here.
  stored = [
    {
      ...ANY_COMMAND,
      turn_limit: 7,
      tools: {
        ...ANY_COMMAND.tools,
        any_command: false,
        allowed_commands: ["npm test"],
      },
    },
  ];
  workspaceChanged();

  const commands = await within(form).findByRole("textbox", {
    name: "Allowed commands",
  });
  expect((commands as HTMLTextAreaElement).value).toBe("npm test");
  expect(
    (
      within(form).getByRole("spinbutton", {
        name: "Turns",
      }) as HTMLInputElement
    ).value,
  ).toBe("7");
  expect(screen.queryByText("Changed somewhere else")).toBeNull();

  fireEvent.change(within(form).getByRole("textbox", { name: "Name" }), {
    target: { value: "Verifier" },
  });

  await waitFor(() => expect(stored[0]?.name).toBe("Verifier"));
  expect(stored[0]).toMatchObject({
    turn_limit: 7,
    tools: { any_command: false, allowed_commands: ["npm test"] },
  });
});

test("an agent changed elsewhere under a change that was not saved asks which to keep", async () => {
  stored = [ANY_COMMAND];
  const workspaceChanged = showChanging();
  const form = await openAgent();
  const name = within(form).getByRole("textbox", {
    name: "Name",
  }) as HTMLInputElement;
  agentUnsavable = "the workspace is busy";
  fireEvent.change(name, { target: { value: "Verifier" } });
  await screen.findByRole("alert");

  agentUnsavable = null;
  stored = [{ ...ANY_COMMAND, name: "Triage bugs" }];
  workspaceChanged();

  const notice = (await screen.findByText("Changed somewhere else")).closest(
    "[data-slot=alert]",
  ) as HTMLElement;
  // Nothing is overwritten, here or there, until the person says.
  expect(name.value).toBe("Verifier");
  expect(stored[0]?.name).toBe("Triage bugs");

  fireEvent.click(
    within(notice).getByRole("button", { name: "Use that version" }),
  );

  await waitFor(() => expect(name.value).toBe("Triage bugs"));
  expect(screen.queryByText("Changed somewhere else")).toBeNull();
  expect(stored[0]?.name).toBe("Triage bugs");
});

test("a save that works after a change elsewhere ends the question, and the form holds what is stored", async () => {
  stored = [ANY_COMMAND];
  const workspaceChanged = showChanging();
  const form = await openAgent();
  const field = (name: string) =>
    within(form).getByRole("textbox", {
      name: new RegExp(`^${name}`),
    }) as HTMLInputElement;
  agentUnsavable = "the workspace is busy";
  fireEvent.change(field("Model"), { target: { value: "FAILME-1" } });
  await screen.findByText(/was not saved/);

  agentUnsavable = null;
  stored = [{ ...ANY_COMMAND, name: "Triage bugs" }];
  workspaceChanged();
  await screen.findByText("Changed somewhere else");

  // The next change is saved whole, over the other one: nothing is left to ask.
  fireEvent.change(field("Model"), { target: { value: "" } });
  await waitFor(() =>
    expect(screen.queryByText("Changed somewhere else")).toBeNull(),
  );
  expect(stored[0]).toMatchObject({ name: "Triage", model: null });
  expect(field("Name").value).toBe("Triage");
});

test("a change made elsewhere while a save is on its way, which then fails, is asked about before anything overwrites it", async () => {
  stored = [ANY_COMMAND];
  const workspaceChanged = showChanging();
  const form = await openAgent();
  const field = (name: string) =>
    within(form).getByRole("textbox", {
      name: new RegExp(`^${name}`),
    }) as HTMLInputElement;
  let answer = () => {};
  agentSaveHeld = new Promise((resolve) => (answer = resolve));
  agentUnsavable = "the workspace is busy";
  fireEvent.change(field("Model"), { target: { value: "FAILME-C" } });

  // While it waits, another desktop renames the agent.
  stored = [{ ...ANY_COMMAND, name: "Triage bugs" }];
  workspaceChanged();
  // The page has read the rename before the save is answered.
  await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
  await act(async () => answer());
  agentSaveHeld = null;
  agentUnsavable = null;

  const notice = (await screen.findByText("Changed somewhere else")).closest(
    "[data-slot=alert]",
  ) as HTMLElement;
  expect(stored[0]?.name).toBe("Triage bugs");
  fireEvent.click(
    within(notice).getByRole("button", { name: "Use that version" }),
  );
  await waitFor(() => expect(field("Name").value).toBe("Triage bugs"));
  expect(field("Model").value).toBe("");
});

test("a failed save after quick saves of its own that worked is not taken for a change elsewhere", async () => {
  stored = [ANY_COMMAND];
  const workspaceChanged = showChanging();
  const form = await openAgent();
  const model = within(form).getByRole("textbox", { name: /^Model/ });
  // A save of its own that the page passes back: what arrives is then older
  // than what the quick saves below store.
  fireEvent.change(model, { target: { value: "A" } });
  await waitFor(() => expect(stored[0]?.model).toBe("A"));
  await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
  let answer = () => {};
  agentSaveHeld = new Promise((resolve) => (answer = resolve));
  // Typed fast: the last is typed while the first is still on its way, and
  // the desktop takes them in turn.
  agentUnsavable = "the workspace is busy";
  agentUnsavableModel = "FAILME";
  fireEvent.change(model, { target: { value: "F" } });
  fireEvent.change(model, { target: { value: "FA" } });
  fireEvent.change(model, { target: { value: "FAILME" } });
  await act(async () => answer());
  await screen.findByText(/Your last change to the agent was not saved/);
  agentSaveHeld = null;
  agentUnsavable = null;
  expect(screen.queryByText("Changed somewhere else")).toBeNull();

  // The page reads again and finds what this form's own saves stored.
  workspaceChanged();
  await act(() => new Promise((resolve) => setTimeout(resolve, 0)));

  expect(stored[0]?.model).toBe("FA");
  expect(screen.queryByText("Changed somewhere else")).toBeNull();
});

test("a list row names a status trigger with what changes, and gives every name in full (a tooltip shows it when cut)", async () => {
  const long = "Mark quick for the weekly release train, stage one of three";
  automations = [
    {
      ...TRIAGE,
      name: long,
      trigger: { kind: "status_changed", to: "Done", from: null },
    },
  ];
  stored = [
    { id: "a1", ...DEFAULTS, name: "Verifier" } as unknown as AutomationAgent,
  ];
  runs = [
    { ...listed("2", "completed", "Login flickers"), automation_name: long },
  ];
  show();

  const row = await within(
    await screen.findByRole("list", { name: "Automations" }),
  ).findByRole("button");
  expect(row.querySelector(".chat-row-title")?.textContent).toBe(long);
  expect(row.querySelector(".chat-row-sub > span")?.textContent).toBe(
    "Status → Done",
  );

  await selectAutomationView("Agents");
  const agent = await within(
    await screen.findByRole("list", { name: "Agents" }),
  ).findByRole("button");
  expect(agent.querySelector(".chat-row-title")?.textContent).toBe("Verifier");

  await selectAutomationView("Runs");
  const run = await screen.findByRole("button", { name: /Login flickers/ });
  expect(run.querySelector(".chat-row-title")?.textContent).toBe(
    "T-2 Login flickers",
  );
});

test("New Automation while a run is open opens the new Automation, not the run", async () => {
  automations = [TRIAGE];
  runs = [listed("2", "needs_attention", "Login flickers")];
  render(
    <ChatClientContext value={createMockChatClient()}>
      <AutomationsView openRun={{ id: "2", key: 1 }} />
    </ChatClientContext>,
  );
  await screen.findByRole("heading", { name: /›\s*T-2/ });

  fireEvent.click(
    screen.getAllByRole("button", { name: "New Automation" })[0]!,
  );

  await waitFor(() => expect(automations).toHaveLength(2));
  await screen.findByRole("application", { name: "Steps" });
  expect(screen.queryByRole("heading", { name: /› Run/ })).toBeNull();
});

test("a form opened again keeps what the last check found when a re-check fails and offers Retry", async () => {
  const client = createMockChatClient();
  const originalHarnesses = client.harnesses;
  await open(client, [
    { id: "a1", ...DEFAULTS, name: "Triage" } as unknown as AutomationAgent,
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));
  const claude = () => screen.getByRole("radio", { name: /Claude Code/ });
  const codex = () => screen.getByRole("radio", { name: /Codex/ });
  await waitFor(() => expect(claude().textContent).toContain("Ready"));
  fireEvent.click(screen.getByRole("button", { name: "Close agent" }));

  client.harnesses = () => Promise.reject(new Error("probe failed"));
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));
  expect(claude().textContent).toContain("Ready");
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("Couldn't check again");
  expect(claude().textContent).toContain("Ready");
  expect(codex().textContent).toContain("Ready");
  expect(screen.queryByText(/cannot run on this computer/)).toBeNull();

  client.harnesses = originalHarnesses;
  client.setHarnesses([
    { id: "claude-code", name: "Claude Code", status: "ready" },
    { id: "codex", name: "Codex", status: "not_installed" },
  ]);
  fireEvent.click(within(alert).getByRole("button", { name: "Retry" }));
  await waitFor(() => expect(codex().textContent).toContain("Not installed"));
  expect(screen.queryByText("Couldn't check again")).toBeNull();
});

test("a partial readiness push after a failed check leaves unreported agents unknown", async () => {
  const client = createMockChatClient();
  const claude = (await client.harnesses()).find(
    ({ id }) => id === "claude-code",
  );
  if (!claude) throw new Error("Expected a Claude Code fixture");
  client.harnesses = () => Promise.reject(new Error("Probe failed"));
  let push: (update: HarnessSnapshot) => void = () => {};
  client.onHarnessSnapshot = (receive) => {
    push = receive;
    return () => {};
  };
  await open(client, [
    { id: "a1", ...DEFAULTS, name: "Triage" } as unknown as AutomationAgent,
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Triage/ }));
  const codex = () => screen.getByRole("radio", { name: /Codex/ });
  await waitFor(() => expect(codex().textContent).toContain("Could not check"));
  act(() =>
    push({
      seq: 1,
      target_seq: 1,
      harness_id: claude.id,
      status: claude,
      usage: null,
      catalog: {
        options: null,
        error: null,
        stale: false,
        version: claude.version ?? null,
      },
      paused: false,
      removed: false,
    }),
  );
  expect(
    screen.getByRole("radio", { name: /Claude Code/ }).textContent,
  ).toContain("Ready");
  expect(codex().textContent).toContain("Could not check");
});

test("a status renamed elsewhere is named again in the list", async () => {
  automations = [
    {
      ...TRIAGE,
      trigger: {
        kind: "status_changed",
        to: "Done",
        from: null,
        to_project_status: "s1",
      },
    },
  ];
  let name = "Published";
  const usual = vi.mocked(invoke).getMockImplementation()!;
  vi.mocked(invoke).mockImplementation(async (command, args) =>
    command === "list_projects"
      ? [
          {
            id: "p1",
            name: "Press",
            path: "",
            paths: [],
            statuses: [
              {
                id: "s1",
                name,
                kind: "Done",
                color: "teal",
                default: true,
              },
            ],
          },
        ]
      : usual(command, args),
  );
  const changed = showChanging();
  expect(await screen.findByText("Status → Published")).toBeTruthy();
  name = "Shipped";
  await changed();
  expect(await screen.findByText("Status → Shipped")).toBeTruthy();
});

test("the Automation library follows Workspace status names without any Projects", async () => {
  automations = [
    {
      ...TRIAGE,
      trigger: {
        kind: "status_changed",
        to: "In progress",
        from: null,
        to_project_status: "shared-review",
      },
    },
  ];
  workspaceStatuses = [
    {
      id: "shared-review",
      name: "Ready for review",
      kind: "In progress",
      color: "teal",
      default: true,
    },
  ];
  const changed = showChanging();
  const rows = await screen.findByRole("list", { name: "Automations" });
  await within(rows).findByText("Status → Ready for review");

  workspaceStatuses = workspaceStatuses.map((status) => ({
    ...status,
    name: "Needs review",
  }));
  changed();
  await within(rows).findByText("Status → Needs review");
});

test("the starts from workflows stand under one heading, closed at first, with their switch", async () => {
  steps = [
    {
      step_id: "s-1",
      step: "Needs triage",
      workflow_id: "w-1",
      workflow: "Bug Fixing",
      agent: "tess",
      access: "read",
      on: true,
      others: [],
    },
  ];
  show();
  const heading = await screen.findByRole("button", { name: /From workflows/ });
  // What is listed is counted, so the page is not empty.
  expect(screen.queryByText("No Automations yet")).toBeNull();
  expect(screen.queryByText("Let agents act on tickets for you")).toBeNull();
  expect(screen.getByText("automations").parentElement?.textContent).toContain(
    "1 automations",
  );
  expect(heading.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(heading);
  fireEvent.click(
    screen.getByRole("button", { name: /Bug Fixing: Needs triage/ }),
  );
  fireEvent.click(
    await screen.findByRole("switch", { name: "On for this desktop" }),
  );
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("switch_steps", {
      steps: ["s-1"],
      on: false,
    }),
  );
});

test("a step's start lists the runs of that step alone", async () => {
  steps = [
    {
      step_id: "s-1",
      step: "Needs triage",
      workflow_id: "w-1",
      workflow: "Bug Fixing",
      agent: "tess",
      access: "read",
      on: true,
      others: [],
    },
  ];
  show();
  fireEvent.click(
    await screen.findByRole("button", { name: /From workflows/ }),
  );
  fireEvent.click(
    screen.getByRole("button", { name: /Bug Fixing: Needs triage/ }),
  );
  fireEvent.click(await screen.findByRole("radio", { name: "Runs" }));

  expect(await screen.findByText("No runs yet.")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("automation_run_list_for_step", {
    stepId: "s-1",
  });
});
