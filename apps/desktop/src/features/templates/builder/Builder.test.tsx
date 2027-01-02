// @vitest-environment jsdom
import {
  cleanup,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault } from "@/test/bridge-defaults";
import { TemplatesPage } from "../TemplatesPage";

const bridge = vi.hoisted(() => ({
  calls: [] as [string, Record<string, unknown>][],
  answer: (() => undefined) as (
    command: string,
    args: Record<string, unknown>,
  ) => unknown,
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: Record<string, unknown>) => {
    bridge.calls.push([command, args]);
    return bridge.answer(command, args);
  },
}));

// The rich editor takes its own test (`Builder.texts.test.tsx`); here a plain
// box stands in for it, to see what the builder does with a change.
vi.mock("@/features/markdown/LazyMarkdownEditor", () => ({
  LazyMarkdownEditor: ({
    label,
    value,
    onChange,
  }: {
    label: string;
    value: string;
    onChange: (text: string) => void;
  }) => (
    <textarea
      aria-label={label}
      value={value}
      onChange={(event) => onChange(event.currentTarget.value)}
    />
  ),
}));

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.scrollIntoView ??= () => {};

type Stored = {
  id: string;
  revision: number;
  file: string;
  missing: { at: string; what: string }[];
  chat_id: string | null;
  before: string | null;
};

let drafts: Stored[] = [];

const small = JSON.stringify({
  ticketd: "template",
  format: 1,
  name: "Small fixes",
  version: 1,
  author: "Mika",
  types: [{ name: "Bug", workflow: "Bug Fixing", fields: ["Severity"] }],
  workflows: [
    {
      name: "Bug Fixing",
      steps: [
        {
          name: "Triage",
          kind: "Todo",
          start: true,
          who: { agent: "Folio", starts: "manual", access: "read" },
          on: { Confirmed: "Done" },
        },
        { name: "Done", kind: "Done", who: "nobody" },
      ],
    },
  ],
  fields: [{ name: "Severity", type: "single", options: { High: "red" } }],
  tags: [{ name: "prod", color: "red" }],
  instructions: [
    { name: "Agent guide", read_for: "every ticket", body: "Read first." },
  ],
  agents: [
    {
      name: "Folio",
      role: "Fixes bugs",
      runs_with: "claude-code",
      instructions: "Fix.",
    },
  ],
});

/** Reads the builder may make. Everything else it sends changes something. */
const READS = new Set([
  "agent_list",
  "chat_harnesses",
  "chat_harness_snapshots",
  "chat_harness_usage_cached",
  "template_drafts",
  "template_library",
  "template_draft_source",
  "saved_templates",
  "template_from",
  "workflow_setup",
  "workflow_counts",
  "workspace_change_token",
]);

const changes = () =>
  bridge.calls.map(([command]) => command).filter((one) => !READS.has(one));

const saved = () =>
  bridge.calls
    .filter(([command]) => command === "save_template_draft")
    .map(([, args]) => JSON.parse(args.file as string));

beforeEach(() => {
  drafts = [
    {
      id: "d1",
      revision: 1,
      file: small,
      missing: [],
      chat_id: null,
      before: null,
    },
  ];
  bridge.calls = [];
  bridge.answer = (command, args) => {
    if (command === "template_drafts") return drafts;
    if (command === "template_library") return [];
    if (command === "saved_templates") return [];
    if (command === "template_from")
      return { file: drafts[0]?.file ?? small, found: [] };
    if (command === "keep_template") return "kept";
    if (command === "delete_saved_template") return null;
    if (command === "delete_template_draft") {
      const removed = drafts.find(({ id }) => id === args.id) ?? null;
      drafts = drafts.filter(({ id }) => id !== args.id);
      return removed;
    }
    if (command === "restore_template_draft") return null;
    if (command === "workflow_setup")
      return { ticket_types: [], workflows: [], follows: [] };
    if (command === "save_template_draft") {
      const over = args.draft as { id: string; revision: number } | null;
      const draft = {
        id: over?.id ?? "d2",
        revision: (over?.revision ?? 0) + 1,
        file: args.file as string,
        chat_id: null,
        before: (args.before ?? null) as string | null,
        // As core says of a draft with no ticket type yet.
        missing: JSON.parse(args.file as string).types
          ? []
          : [{ at: "New template", what: "add a ticket type" }],
      };
      return { kind: "saved", draft };
    }
    if (command === "workspace_change_token") return 1;
    return bridgeDefault(command, args as never);
  };
});
afterEach(cleanup);

const show = () =>
  render(
    <TestReads>
      <StatusLineRegion>
        <TemplatesPage />
      </StatusLineRegion>
    </TestReads>,
  );

async function openDraft(user: ReturnType<typeof userEvent.setup>) {
  await user.click(await screen.findByRole("button", { name: /^Small fixes/ }));
}

test("every edit in the builder sends only the save of the draft", async () => {
  const user = userEvent.setup();
  show();
  await openDraft(user);
  expect(bridge.calls.filter(([c]) => c === "save_template_draft")).toEqual([]);

  // A step: when its Agent starts, and what it may do.
  await user.click(screen.getByRole("button", { name: "Triage, Todo" }));
  let panel = screen.getByRole("complementary", { name: "Triage" });
  await user.click(within(panel).getByRole("radio", { name: "Automatic" }));
  await waitFor(() =>
    expect(saved().at(-1).workflows[0].steps[0].who.starts).toBe("automatic"),
  );
  // What it may do there, which whoever uses the template is asked to allow.
  await user.click(within(panel).getByRole("combobox", { name: "Access" }));
  await user.click(
    await screen.findByRole("option", { name: "Edit files and run commands" }),
  );
  await waitFor(() =>
    expect(saved().at(-1).workflows[0].steps[0].who.access).toBe("edit"),
  );
  await user.keyboard("{Escape}");

  // The type's field, and an option of it.
  await user.click(
    screen.getByRole("button", { name: "Edit the field Severity" }),
  );
  panel = screen.getByRole("complementary", { name: "Severity" });
  await user.click(
    within(panel).getByRole("switch", { name: "Show on cards" }),
  );
  await waitFor(() => expect(saved().at(-1).fields[0].on_cards).toBe(true));
  await user.click(within(panel).getByRole("button", { name: "Close panel" }));

  // What Agents read first.
  await user.click(screen.getByRole("button", { name: /Agent guide/ }));
  panel = screen.getByRole("complementary", { name: "Agent guide" });
  const body = within(panel).getByRole("textbox", { name: "What they read" });
  await user.clear(body);
  await user.type(body, "Name the result.");
  await user.tab();
  await waitFor(() =>
    expect(saved().at(-1).instructions[0].body).toBe("Name the result."),
  );
  await user.click(within(panel).getByRole("button", { name: "Close panel" }));

  // An Agent it brings; a rename follows the step that names it.
  await user.click(screen.getByRole("button", { name: /Folio/ }));
  panel = screen.getByRole("complementary", { name: "Folio" });
  const name = within(panel).getByRole("textbox", { name: "Name" });
  await user.clear(name);
  await user.type(name, "Iris{Enter}");
  await waitFor(() =>
    expect(saved().at(-1).workflows[0].steps[0].who.agent).toBe("Iris"),
  );
  await user.click(
    within(screen.getByRole("complementary", { name: "Iris" })).getByRole(
      "button",
      { name: "Close panel" },
    ),
  );

  // The tags it brings.
  await user.click(screen.getByRole("button", { name: "Edit tags" }));
  panel = screen.getByRole("complementary", { name: "Tags" });
  await user.click(within(panel).getByRole("button", { name: "Add tag" }));
  await user.type(
    within(panel).getByRole("textbox", { name: "Option 2" }),
    "dev{Enter}",
  );
  await waitFor(() => expect(saved().at(-1).tags).toHaveLength(2));
  await user.click(within(panel).getByRole("button", { name: "Close panel" }));

  // Trying the example changes nothing.
  const before = changes().length;
  await user.click(screen.getByRole("radio", { name: "Preview" }));
  await user.click(screen.getByRole("radio", { name: "Build" }));
  expect(changes()).toHaveLength(before);

  expect([...new Set(changes())]).toEqual(["save_template_draft"]);
});

test("each change can be undone and redone, and each is saved", async () => {
  const user = userEvent.setup();
  show();
  await openDraft(user);
  const undo = screen.getByRole("button", { name: "Undo" });
  const redo = screen.getByRole("button", { name: "Redo" });
  expect(undo.hasAttribute("disabled")).toBe(true);

  await user.click(screen.getByRole("button", { name: "Add type" }));
  await user.click(await screen.findByRole("menuitem", { name: "New type" }));
  await waitFor(() => expect(saved().at(-1).types).toHaveLength(2));
  await user.click(undo);
  await waitFor(() => expect(saved().at(-1).types).toHaveLength(1));
  expect(saved().at(-1).workflows).toHaveLength(1);
  await user.click(redo);
  await waitFor(() => expect(saved().at(-1).types).toHaveLength(2));
  expect([...new Set(changes())]).toEqual(["save_template_draft"]);
});

/** The draft as its Chat saved it: renamed, with a field added to Bug. */
const chats = () => {
  const theirs = JSON.parse(small);
  theirs.name = "Theirs";
  theirs.types[0].fields = ["Severity", "Environment"];
  theirs.fields.push({ name: "Environment", type: "text" });
  return {
    id: "d1",
    revision: 5,
    file: JSON.stringify(theirs),
    missing: [],
    chat_id: "chat-1",
    before: small,
  };
};

test("a save over a newer draft keeps both your change and its changes", async () => {
  const user = userEvent.setup();
  const answer = bridge.answer;
  let refused = false;
  bridge.answer = (command, args) => {
    if (command !== "save_template_draft" || refused)
      return answer(command, args);
    refused = true;
    return { kind: "changed", draft: chats() };
  };
  show();
  await openDraft(user);
  await user.click(screen.getByRole("button", { name: "Add type" }));
  await user.click(await screen.findByRole("menuitem", { name: "New type" }));
  await waitFor(() => expect(saved()).toHaveLength(2));
  expect(screen.getByRole("textbox", { name: "Template name" })).toHaveProperty(
    "value",
    "Theirs",
  );
  const last = saved().at(-1);
  expect(last.name).toBe("Theirs");
  expect(last.types.map((one: { name: string }) => one.name)).toEqual([
    "Bug",
    "New type",
  ]);
  expect(last.types[0].fields).toEqual(["Severity", "Environment"]);
});

test("the Chat's changes are kept or taken back one by one, with Undo", async () => {
  const user = userEvent.setup();
  drafts = [chats()];
  show();
  await user.click(await screen.findByRole("button", { name: /^Theirs/ }));
  expect(screen.getByText("2 changes in the draft")).toBeTruthy();
  await user.click(screen.getByRole("button", { name: "Review changes" }));
  await user.click(screen.getByRole("checkbox", { name: "Name" }));
  await user.click(screen.getByRole("button", { name: "Keep 1 change" }));
  await waitFor(() => expect(saved().at(-1).name).toBe("Small fixes"));
  expect(saved().at(-1).types[0].fields).toEqual(["Severity", "Environment"]);
  expect(saved().at(-1).fields.at(-1).name).toBe("Environment");
  expect(screen.queryByText(/in the draft$/)).toBeNull();

  await user.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(saved().at(-1).name).toBe("Theirs"));
  expect(screen.getByText("2 changes in the draft")).toBeTruthy();
  expect([...new Set(changes())]).toEqual(["save_template_draft"]);
});

test("Build your own is the one name, and it starts with nothing", async () => {
  const user = userEvent.setup();
  drafts = [];
  show();
  const build = await screen.findAllByRole("button", {
    name: /Build your own/,
  });
  expect(screen.queryByRole("button", { name: /Build a template/ })).toBeNull();
  await user.click(build[0]!);
  expect(await screen.findByText("Nothing here yet")).toBeTruthy();
  expect(
    screen
      .getByRole("button", { name: "Use this template" })
      .hasAttribute("disabled"),
  ).toBe(true);
  expect(saved()[0]).toMatchObject({ format: 1, name: "New template" });

  await user.click(screen.getByRole("button", { name: "Add a ticket type" }));
  await user.click(await screen.findByRole("menuitem", { name: "New type" }));
  await waitFor(() => expect(saved().at(-1).types).toHaveLength(1));
  expect([...new Set(changes())]).toEqual(["save_template_draft"]);
});

const sent = (name: string) =>
  bridge.calls.filter(([command]) => command === name).map(([, args]) => args);

test("Save… keeps the draft as one of yours, and Undo brings the draft back", async () => {
  const user = userEvent.setup();
  show();
  await openDraft(user);
  await user.click(screen.getByRole("button", { name: "Save…" }));
  const dialog = await screen.findByRole("dialog");
  expect(within(dialog).queryByText("What to save")).toBeNull();
  await waitFor(() =>
    expect(sent("template_from").at(-1)).toMatchObject({
      source: { kind: "draft", id: "d1" },
      name: "Small fixes",
      author: "Mika",
      keep: [],
    }),
  );
  const save = within(dialog).getByRole("button", { name: "Save template" });
  await waitFor(() => expect(save.getAttribute("aria-busy")).toBeNull());
  await user.click(save);

  expect(await screen.findByText("Saved Small fixes to Yours")).toBeTruthy();
  expect(sent("keep_template")).toHaveLength(1);
  expect(sent("delete_template_draft")).toEqual([{ id: "d1" }]);

  await user.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() =>
    expect(sent("delete_saved_template")).toEqual([{ id: "kept" }]),
  );
  expect(sent("restore_template_draft")).toEqual([
    { draft: expect.objectContaining({ id: "d1" }) },
  ]);
  expect(sent("save_template_draft")).toEqual([]);
});

test("a draft can be deleted, and Undo brings back that same draft", async () => {
  const user = userEvent.setup();
  const kept = { ...drafts[0]!, chat_id: "c1", before: small };
  drafts = [kept];
  show();
  await user.click(
    await screen.findByRole("button", {
      name: "More for the draft Small fixes",
    }),
  );
  await user.click(
    await screen.findByRole("menuitem", { name: "Delete draft" }),
  );
  await waitFor(() =>
    expect(sent("delete_template_draft")).toEqual([{ id: "d1" }]),
  );
  await user.click(await screen.findByRole("button", { name: "Undo" }));
  await waitFor(() =>
    expect(sent("restore_template_draft")).toEqual([{ draft: kept }]),
  );
  expect(sent("save_template_draft")).toEqual([]);
});
