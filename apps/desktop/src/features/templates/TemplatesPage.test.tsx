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

const bugType = {
  id: "bugs",
  name: "Bug",
  icon: "",
  color: "neutral",
  about: "",
  description: "",
  agent_id: null,
  instructions: "",
};

const status = (id: string, name: string) => ({
  id,
  name,
  kind: "Todo",
  color: "neutral",
});

// Where Bug's tickets go, once it takes the template's workflow.
const taken = {
  ...preview,
  setup: {
    basis: "reviewed",
    affected_tickets: 3,
    older_devices: [],
    inactive_devices: [],
    mappings: [
      {
        key: "bug fixing:builtin-2",
        source: status("builtin-2", "Todo"),
        workflow_id: "fixing",
        count: 3,
        suggested: status("Needs triage", "Needs triage"),
        choices: [status("Needs triage", "Needs triage")],
      },
    ],
  },
};

function bridge(library: string[], types: unknown[] = []) {
  invoke.mockImplementation(async (command, args) => {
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
        return (args as { choice: { take: string[] } }).choice.take.length
          ? taken
          : preview;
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
  bridge([file], [bugType]);
  page(<TemplatesPage />);
  fireEvent.click(await screen.findByRole("button", { name: /Small fixes/ }));
  expect(screen.getByText("Nobody reported this before.")).toBeTruthy();
  expect(writes()).toEqual([]);

  fireEvent.click(screen.getByRole("button", { name: "Use this template" }));
  const dialog = screen.getByRole("dialog");
  fireEvent.click(
    await within(dialog).findByRole("button", { name: "What it adds" }),
  );
  expect(within(dialog).getByText("Tags")).toBeTruthy();
  expect(within(dialog).getByText("prod")).toBeTruthy();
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

test("a type that takes the new workflow shows where its tickets go, under it", async () => {
  bridge([file], [bugType]);
  page(<TemplatesPage />);
  fireEvent.click(await screen.findByRole("button", { name: /Small fixes/ }));
  fireEvent.click(screen.getByRole("button", { name: "Use this template" }));
  const table = await within(screen.getByRole("dialog")).findByRole("list", {
    name: "Which workflow your types follow",
  });
  expect(within(table).queryByText("Todo")).toBeNull();

  fireEvent.keyDown(
    within(table).getByRole("combobox", { name: "Workflow of Bug" }),
    { key: "Enter" },
  );
  fireEvent.click(screen.getByRole("option", { name: "Bug Fixing" }));

  expect(await within(table).findByText("Todo")).toBeTruthy();
  expect(within(table).getByText("3 tickets")).toBeTruthy();
  expect(
    within(table).getByRole("combobox", { name: "Bug tickets at Todo go to" }),
  ).toBeTruthy();
});

test("the drawing goes only as far as the example ticket has come", async () => {
  bridge([file]);
  page(<TemplatesPage />);
  fireEvent.click(await screen.findByRole("button", { name: /Small fixes/ }));
  const drawing = () =>
    document.querySelector<HTMLElement>(".tpl-stage .route")!;
  expect(drawing().dataset.made).toBeUndefined();

  fireEvent.click(screen.getByRole("button", { name: /^Next step/ }));

  expect(drawing().dataset.made).toBe("true");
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

test("the Agents part lists them beside what the chosen one is told", async () => {
  const withAgents = JSON.parse(file) as {
    workflows: { steps: Record<string, unknown>[] }[];
    agents?: unknown;
  };
  withAgents.agents = [
    {
      name: "Tess",
      role: "Triage",
      runs_with: "claude-code",
      instructions: "Ask one clear question.",
    },
    {
      name: "Iris",
      role: "Code reviewer",
      runs_with: "codex",
      instructions: "Check work you did not do.",
    },
  ];
  withAgents.workflows[0]!.steps[0]!.who = { agent: "Tess" };
  withAgents.workflows[0]!.steps[0]!.about = "Say what is missing.";
  bridge([JSON.stringify(withAgents)]);
  page(<TemplatesPage />);
  fireEvent.click(await screen.findByRole("button", { name: /Small fixes/ }));
  // A narrow window lists the parts under the part, which must come into view.
  const shown = vi.spyOn(Element.prototype, "scrollIntoView");
  fireEvent.click(
    within(
      screen.getByRole("navigation", { name: "What is in the template" }),
    ).getByRole("button", { name: /^Agents/ }),
  );
  expect(shown).toHaveBeenCalledWith({ block: "start" });
  shown.mockRestore();

  const told = screen.getByRole("region", { name: "What Tess is told" });
  expect(within(told).getByText("Ask one clear question.")).toBeTruthy();
  expect(within(told).getByText("At its steps")).toBeTruthy();
  expect(within(told).getByText("Say what is missing.")).toBeTruthy();

  fireEvent.click(screen.getByRole("radio", { name: /Iris/ }));
  const next = screen.getByRole("region", { name: "What Iris is told" });
  expect(within(next).getByText("Check work you did not do.")).toBeTruthy();
  expect(within(next).queryByText("At its steps")).toBeNull();
});

test("only kinds of work that have a template get a tab, and a small library needs none first", async () => {
  bridge([file]);
  page(<StartPage projects={[]} guide={<p>Create your first ticket</p>} />);
  await screen.findByRole("radio", { name: /Small fixes/ });
  expect(screen.queryByText("Engineering")).toBeNull();
  cleanup();

  page(<TemplatesPage />);
  await screen.findByRole("button", { name: /Small fixes/ });
  expect(screen.getByRole("radio", { name: "Engineering" })).toBeTruthy();
  expect(screen.queryByRole("radio", { name: "Content" })).toBeNull();
});

test("a template's parts say what is asked, grouped and readable, without Markdown marks", async () => {
  const full = JSON.parse(file) as Record<string, unknown>;
  full.types = [
    {
      name: "Bug",
      fields: ["Severity"],
      starting_description: "## What happened\n\n## Done when\n- [ ] Fixed",
    },
  ];
  full.fields = [
    { name: "Severity", type: "single", options: { Major: "red" } },
  ];
  full.tags = [{ name: "prod", one_of: "Found in" }, { name: "security" }];
  full.instructions = [
    {
      name: "Agent guide",
      read_for: "every ticket",
      body: "Name the result.\n\n## Before you hand it on\n\nAsk.",
    },
  ];
  bridge([JSON.stringify(full)]);
  page(<TemplatesPage />);
  fireEvent.click(await screen.findByRole("button", { name: /Small fixes/ }));
  const show = (name: RegExp) =>
    fireEvent.click(
      within(
        screen.getByRole("navigation", { name: "What is in the template" }),
      ).getByRole("button", { name }),
    );

  show(/^Ticket types/);
  expect(screen.getByText("Asks for: What happened, done when.")).toBeTruthy();
  show(/^Fields/);
  expect(screen.getByText("On Bug")).toBeTruthy();
  show(/^Tags/);
  expect(screen.getByText("Found in")).toBeTruthy();
  expect(screen.getByText("Other tags")).toBeTruthy();
  show(/^Instructions/);
  expect(
    screen.getByRole("heading", { name: "Before you hand it on" }),
  ).toBeTruthy();
});

const kept =
  "Bug Fixing changed since the template was added, so its text was kept.";

test.each(["the status line", "the page"])(
  "Undo from %s brings the preview back and says what was kept",
  async (where) => {
    bridge([file], [bugType]);
    const answer = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (command, args) =>
      command === "undo_template"
        ? { undone: "used", notices: [kept] }
        : answer(command, args),
    );
    page(<TemplatesPage />);
    fireEvent.click(await screen.findByRole("button", { name: /Small fixes/ }));
    fireEvent.click(screen.getByRole("button", { name: "Use this template" }));
    const dialog = screen.getByRole("dialog");
    await within(dialog).findByRole("button", { name: "What it adds" });
    fireEvent.click(
      within(dialog).getByRole("button", { name: /Use in Workspace/ }),
    );
    await screen.findByRole("heading", { name: "Your setup is ready" });

    // The page's button comes first; the status line is last in the document.
    const undos = await vi.waitFor(() => {
      const found = screen.getAllByRole("button", { name: "Undo" });
      expect(found).toHaveLength(2);
      return found;
    });
    fireEvent.click(undos[where === "the page" ? 0 : 1]!);

    expect(
      await screen.findByText(`Took back Small fixes. ${kept}`),
    ).toBeTruthy();
    expect(
      screen.queryByRole("heading", { name: "Your setup is ready" }),
    ).toBeNull();
    expect(
      screen.getByRole("button", { name: "Use this template" }),
    ).toBeTruthy();
    await vi.waitFor(() =>
      expect(screen.queryByRole("button", { name: "Undo" })).toBeNull(),
    );
  },
);
