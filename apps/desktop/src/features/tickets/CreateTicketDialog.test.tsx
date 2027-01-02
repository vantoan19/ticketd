import { revealFailureDetails } from "@/test/failure-details";
// @vitest-environment jsdom
import { useRef, useState, type ComponentProps } from "react";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import type { Project, Ticket } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import { DraftRecoveryProvider } from "@/lib/draft-recovery";
import type { DraftRetention } from "@/lib/api/attachments";
import { TestReads } from "@/lib/workspace-reads/testing";
import { CreateTicketDialog } from "./CreateTicketDialog";
import { WorkspaceStatusColumns } from "./workspace-statuses";
import { ticketFor } from "./open-ticket/parts/ticket-fixture";

// The description editor and its source editor load lazily. Load them once up front so no test waits on
// the import, which is slow when many test files start together.
beforeAll(async () => {
  const editor = await import("@/features/markdown/MarkdownEditor");
  await editor.LazySourceEditor.preload();
});

// What the tag search answers; empty unless a test sets it.
const answers = vi.hoisted(() => ({
  tags: [] as string[],
  invoke:
    vi.fn<
      (command: string, args?: Record<string, unknown>) => Promise<unknown>
    >(),
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: answers.invoke,
}));
vi.mock("@uiw/react-codemirror", () => ({
  default: ({
    value,
    onChange,
    readOnly,
    "aria-label": label,
  }: {
    value: string;
    onChange: (value: string) => void;
    readOnly: boolean;
    "aria-label": string;
  }) => (
    <textarea
      aria-label={label}
      readOnly={readOnly}
      value={value}
      onChange={(event) => onChange(event.target.value)}
      // CodeMirror binds Mod-Enter (insert blank line) and handles the event.
      onKeyDown={(event) => {
        if (event.key === "Enter" && (event.ctrlKey || event.metaKey))
          event.preventDefault();
      }}
    />
  ),
}));
window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView = () => {};
afterEach(() => {
  cleanup();
  answers.tags = [];
  answers.invoke.mockReset();
  localStorage.removeItem("ticketd.preferences");
});
beforeEach(() => {
  answers.invoke.mockImplementation(async (command) => {
    if (command === "search_tags") return answers.tags;
    if (command === "ticket_tag_vocabulary")
      return { groups: [], tags: [], read_only: false };
    if (command === "draft_retentions") return [];
    if (command === "draft_cutover_pending") return false;
    return null;
  });
});

function recoveryBridge({ failFirstRelease = true } = {}) {
  const records = new Map<string, DraftRetention>();
  let releaseAttempts = 0;
  let failNextRelease = failFirstRelease;
  answers.invoke.mockImplementation(async (command, args) => {
    if (command === "search_tags") return answers.tags;
    if (command === "ticket_tag_vocabulary")
      return { groups: [], tags: [], read_only: false };
    if (command === "draft_retentions") return [...records.values()];
    if (command === "draft_cutover_pending") return false;
    if (command === "retain_draft") {
      const draft = args?.draft as DraftRetention;
      if (draft.owner === "new-ticket" && draft.payload === null) {
        releaseAttempts += 1;
        if (failNextRelease) {
          failNextRelease = false;
          throw new Error("Recovery storage is temporarily unavailable");
        }
      }
      const saved = { ...draft, revision: draft.revision + 1 };
      records.set(saved.owner, saved);
      return saved;
    }
    return null;
  });
  return { records, getReleaseAttempts: () => releaseAttempts };
}

function Harness({
  create,
  navigation = { project: "all", plan: "" },
  projects = [],
  plans = [],
  seed,
}: {
  seed?: ComponentProps<typeof CreateTicketDialog>["seed"];
  create: (
    title: string,
    body: string,
    status: string,
    project: string | null,
    plan: string | null,
    tags: string[],
    keepOpen: boolean,
    requestId?: string,
    followCreated?: boolean,
  ) => Promise<string>;
  navigation?: { project: string; plan: string };
  projects?: Project[];
  plans?: Plan[];
}) {
  const [open, setOpen] = useState(true);
  const triggerRef = useRef<HTMLButtonElement>(null);
  return (
    <TestReads>
      <button ref={triggerRef} onClick={() => setOpen(true)}>
        New ticket
      </button>
      <CreateTicketDialog
        open={open}
        onOpenChange={setOpen}
        triggerRef={triggerRef}
        navigation={navigation}
        projects={projects}
        plans={plans}
        {...(seed && { seed })}
        create={create}
      />
    </TestReads>
  );
}

test("editor modes and toolbar actions never create a ticket; explicit submission retains a failed description draft", async () => {
  const create = vi.fn().mockRejectedValue(new Error("Disk full"));
  render(<Harness create={create} />);
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Draft ticket" },
  });
  expect(
    await screen.findByRole("textbox", { name: "Description rich text" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Edit Markdown source" }));
  const source = screen.getByRole("textbox", { name: "Description source" });
  fireEvent.change(source, { target: { value: "# Draft\n\n- [ ] Keep this" } });
  // Source mode keeps CodeMirror's own Mod-Enter binding; it does not create.
  fireEvent.keyDown(source, { key: "Enter", ctrlKey: true });
  fireEvent.keyDown(source, { key: "Enter", metaKey: true });
  expect(create).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Use rich editor" }));
  fireEvent.focus(
    screen.getByRole("textbox", { name: "Description rich text" }),
  );
  expect(create).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await revealFailureDetails();
  expect(screen.getByRole("alert").textContent).toContain("Disk full");
  expect(create).toHaveBeenCalledWith(
    "Draft ticket",
    "# Draft\n\n- [ ] Keep this",
    "Todo",
    null,
    null,
    [],
    false,
    expect.any(String),
    true,
    {},
  );
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  fireEvent.click(screen.getByRole("button", { name: "New ticket" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Edit Markdown source" }),
  );
  expect(
    screen.getByRole("textbox", { name: "Description source" }),
  ).toHaveProperty("value", "# Draft\n\n- [ ] Keep this");
  expect(screen.getByText(/Draft restored/)).toBeTruthy();
});

test("picking and clearing a ticket type keeps a person's description in a projectless draft", async () => {
  const fallback = answers.invoke.getMockImplementation();
  answers.invoke.mockImplementation(async (command, args) =>
    command === "workflow_setup"
      ? {
          ticket_types: [
            {
              id: "bug",
              name: "Bug",
              icon: "Bug",
              color: "red",
              about: "",
              description: "Steps to reproduce",
              agent_id: null,
              instructions: "",
            },
          ],
        }
      : fallback?.(command, args),
  );
  const create = vi.fn().mockResolvedValue("T-KQ1");
  render(<Harness create={create} />);
  fireEvent.click(await screen.findByRole("button", { name: "Type: No type" }));
  fireEvent.click(screen.getByRole("option", { name: "Bug" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Edit Markdown source" }),
  );
  const source = screen.getByRole("textbox", { name: "Description source" });
  expect(source).toHaveProperty("value", "Steps to reproduce");
  fireEvent.change(source, { target: { value: "What I saw" } });
  fireEvent.click(screen.getByRole("button", { name: "Type: Bug" }));
  fireEvent.click(screen.getByRole("option", { name: "No type" }));
  expect(source).toHaveProperty("value", "What I saw");
  fireEvent.click(screen.getByRole("button", { name: "Type: No type" }));
  fireEvent.click(screen.getByRole("option", { name: "Bug" }));
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Missing attachment" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await waitFor(() => expect(create).toHaveBeenCalledOnce());
  expect(create.mock.calls[0]?.[1]).toBe("What I saw");
  expect(create.mock.calls[0]?.[3]).toBeNull();
  expect(create.mock.calls[0]?.[9].ticketType).toBe("bug");
});

test("a stale new ticket type releases the draft so another type can be chosen", async () => {
  const originalType = {
    id: "bug",
    name: "Bug",
    icon: "bug",
    color: "red",
    about: "",
    description: "Steps to reproduce",
    agent_id: null,
    instructions: "",
  };
  let types = [originalType];
  const fallback = answers.invoke.getMockImplementation();
  answers.invoke.mockImplementation(async (command, args) =>
    command === "workflow_setup"
      ? { ticket_types: types }
      : fallback?.(command, args),
  );
  const create = vi
    .fn()
    .mockImplementationOnce(async () => {
      types = [];
      throw { code: "ticket_type", message: 'Unknown ticket type "bug".' };
    })
    .mockResolvedValueOnce("T-KQ1");
  render(<Harness create={create} />);
  fireEvent.click(await screen.findByRole("button", { name: "Type: No type" }));
  fireEvent.click(screen.getByRole("option", { name: "Bug" }));
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Report" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  const unavailable = await screen.findByRole("button", {
    name: "Type: Unavailable type",
  });
  expect(unavailable).toHaveProperty("disabled", false);
  fireEvent.click(unavailable);
  fireEvent.click(screen.getByRole("option", { name: "No type" }));
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await waitFor(() => expect(create).toHaveBeenCalledTimes(2));
  expect(create.mock.calls[1]?.[1]).toBe("");
  expect(create.mock.calls[1]?.[9].ticketType).toBeUndefined();
  expect(create.mock.calls[1]?.[7]).not.toBe(create.mock.calls[0]?.[7]);
});

test("the empty description says what to write and that Markdown works", async () => {
  render(<Harness create={vi.fn()} />);
  const editor = await screen.findByRole("textbox", {
    name: "Description rich text",
  });
  expect(editor.style.getPropertyValue("--editor-placeholder")).toBe(
    '"Add a description or type / for blocks"',
  );
});

test("Create ticket stays disabled until there is a title without a redundant visible hint", () => {
  const create = vi.fn();
  render(<Harness create={create} />);
  const button = screen.getByRole("button", { name: "Create ticket" });
  expect(button).toHaveProperty("disabled", true);
  expect(screen.queryByText("Add a title to create")).toBeNull();
  expect(button.getAttribute("aria-describedby")).toBeTruthy();
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Ready" },
  });
  expect(button).toHaveProperty("disabled", false);
  expect(screen.queryByText("Add a title to create")).toBeNull();
});

test("the primary shortcut hint names the platform modifier", () => {
  vi.spyOn(navigator, "platform", "get").mockReturnValue("Linux x86_64");
  render(<Harness create={vi.fn()} />);
  const button = screen.getByRole("button", { name: /^Create ticket/ });
  expect(button.textContent).toBe("Create ticketCtrl+Enter");
  expect(button.getAttribute("aria-keyshortcuts")).toBe("Control+Enter");
  vi.restoreAllMocks();
});

test("the first submission keeps the Create ticket label while a save is pending", async () => {
  const create = vi.fn(() => new Promise<string>(() => {}));
  render(<Harness create={create} />);
  const title = screen.getByRole("textbox", { name: "Title" });
  fireEvent.change(title, { target: { value: "Pending ticket" } });
  const primary = screen.getByRole("button", { name: "Create ticket" });
  fireEvent.click(primary);
  await waitFor(() => expect(create).toHaveBeenCalledOnce());
  expect(screen.getByRole("button", { name: "Create ticket" })).toBe(primary);
  expect(primary.getAttribute("aria-busy")).toBe("true");
  fireEvent.keyDown(primary, { key: "Enter", ctrlKey: true });
  expect(create).toHaveBeenCalledOnce();
});

test("opening from a project scope preselects that project", () => {
  render(
    <Harness
      create={vi.fn()}
      navigation={{ project: "p", plan: "" }}
      projects={[{ id: "p", name: "Desktop app", path: "/w", paths: ["/w"] }]}
    />,
  );
  expect(
    screen.getByRole("button", { name: "Project: Desktop app" }),
  ).toBeTruthy();
});

test("Create ticket from selection seeds the body in the source project, with an empty title, and saves nothing", async () => {
  const create = vi.fn().mockResolvedValue("T-KQ1");
  const body =
    "> Lock the account.\n\nFrom [T-KQ12](ticketd://ticket/T-KQ12)\n";
  render(
    <Harness
      create={create}
      navigation={{ project: "other", plan: "" }}
      projects={[
        { id: "p", name: "Desktop app", path: "/w", paths: ["/w"] },
        { id: "other", name: "Other", path: "/o", paths: ["/o"] },
      ]}
      seed={{ key: 1, body, project: "p" }}
    />,
  );
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "",
  );
  expect(
    screen.getByRole("button", { name: "Project: Desktop app" }),
  ).toBeTruthy();
  fireEvent.click(
    await screen.findByRole("button", { name: "Edit Markdown source" }),
  );
  expect(
    screen.getByRole("textbox", { name: "Description source" }),
  ).toHaveProperty("value", body);
  expect(screen.getByRole("button", { name: "Create ticket" })).toHaveProperty(
    "disabled",
    true,
  );
  expect(create).not.toHaveBeenCalled();
});

function recordLinks() {
  const linked: unknown[] = [];
  answers.invoke.mockImplementation(async (command, args) => {
    if (command === "set_note_link") linked.push(args);
    if (command === "search_tags") return [];
    if (command === "ticket_tag_vocabulary")
      return { groups: [], tags: [], read_only: false };
    if (command === "draft_retentions") return [];
    return command === "draft_cutover_pending" ? false : null;
  });
  return linked;
}

test("a ticket from a note starts filled in; Cancel creates nothing and Create links the note", async () => {
  const create = vi.fn().mockResolvedValue("T-CK79");
  const onLinked = vi.fn();
  const linked = recordLinks();
  render(
    <Harness
      create={create}
      navigation={{ project: "p", plan: "" }}
      projects={[{ id: "p", name: "Desktop app", path: "/w", paths: ["/w"] }]}
      seed={{
        key: 1,
        title: "Sample pack",
        body: "Three papers.\n\nFrom Spring collection",
        tags: ["pricing"],
        project: null,
        note: "n1",
        onLinked,
      }}
    />,
  );
  const title = () => screen.getByRole("textbox", { name: "Title" });
  expect(title()).toHaveProperty("value", "Sample pack");
  expect(
    screen.getByRole("button", { name: "Project: No project" }),
  ).toBeTruthy();
  // A board hides its selection bar while this is open.
  expect(document.body.dataset.createTicket).toBe("");
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(document.body.dataset.createTicket).toBeUndefined();
  expect(create).not.toHaveBeenCalled();
  expect(linked).toEqual([]);
  // What was filled in is kept, as any unsent ticket is.
  fireEvent.click(screen.getByRole("button", { name: "New ticket" }));
  expect(title()).toHaveProperty("value", "Sample pack");
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await waitFor(() => expect(onLinked).toHaveBeenCalledWith("T-CK79"));
  expect(create.mock.calls[0]?.slice(0, 6)).toEqual([
    "Sample pack",
    "Three papers.\n\nFrom Spring collection",
    "Todo",
    null,
    null,
    ["pricing"],
  ]);
  expect(linked).toEqual([
    expect.objectContaining({
      noteId: "n1",
      record: "T-CK79",
      linked: true,
    }),
  ]);
});

test("a ticket from a note starts in the own status of the Project picked for it", async () => {
  const linked = recordLinks();
  const create = vi.fn().mockResolvedValue("T-CK79");
  const idea = { id: "idea", name: "Idea", kind: "Todo", color: "teal" };
  render(
    <Harness
      create={create}
      projects={[
        {
          id: "p",
          name: "Press kit",
          path: "/w",
          paths: ["/w"],
          statuses: [{ ...idea, kind: "Todo", color: "teal", default: true }],
        },
      ]}
      seed={{ key: 1, title: "Note a", body: "", project: null, note: "a" }}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Project: No project" }));
  fireEvent.click(await screen.findByRole("option", { name: /Press kit/ }));
  expect(screen.getByRole("button", { name: "Status: Idea" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await waitFor(() => expect(linked).toMatchObject([{ noteId: "a" }]));
  const [sent] = create.mock.calls;
  expect(sent).toContain("p");
  expect(sent?.at(-1)).toMatchObject({ projectStatus: "idea" });
});

test("another note replaces an untouched draft and joins an edited one, with its link", async () => {
  const seeds = ["a", "b", "c"].map((id, key) => ({
    key: key + 1,
    title: `Note ${id}`,
    body: `Words ${id}`,
    tags: [id],
    project: null,
    note: id,
  }));
  const linked = recordLinks();
  const create = vi.fn().mockResolvedValue("T-CK79");
  const page = render(<Harness create={create} seed={seeds[0]!} />);
  const title = () => screen.getByRole("textbox", { name: "Title" });

  // Nobody touched what "a" filled in: "b" takes its place.
  page.rerender(<Harness create={create} seed={seeds[1]!} />);
  expect(title()).toHaveProperty("value", "Note b");

  fireEvent.change(title(), { target: { value: "Mine" } });
  page.rerender(<Harness create={create} seed={seeds[2]!} />);
  expect(title()).toHaveProperty("value", "Mine");
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await waitFor(() => expect(linked).toHaveLength(2));
  expect(create.mock.calls[0]?.slice(0, 6)).toEqual([
    "Mine",
    "Words b\n\nNote c\n\nWords c",
    "Todo",
    null,
    null,
    ["b", "c"],
  ]);
  expect(linked).toMatchObject([{ noteId: "b" }, { noteId: "c" }]);
});

test("Ctrl+Enter in the title creates the ticket", async () => {
  const create = vi.fn().mockResolvedValue("T-KQ1");
  render(<Harness create={create} />);
  const title = screen.getByRole("textbox", { name: "Title" });
  fireEvent.change(title, { target: { value: "Quick" } });
  fireEvent.keyDown(title, { key: "Enter", ctrlKey: true });
  await waitFor(() => expect(create).toHaveBeenCalledTimes(1));
});

async function focusedEditor() {
  const editor = await screen.findByRole("textbox", {
    name: "Description rich text",
  });
  // jsdom does not implement the contenteditable property Slate checks.
  Object.defineProperty(editor, "isContentEditable", { value: true });
  editor.focus();
  return editor;
}

test("Ctrl or Cmd+Enter in the focused Description editor creates the ticket; other keys do not", async () => {
  const create = vi.fn().mockResolvedValue("T-KQ1");
  render(<Harness create={create} />);
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "From editor" },
  });
  const editor = await focusedEditor();
  fireEvent.keyDown(editor, { key: "Enter" });
  fireEvent.keyDown(editor, { key: "Enter", ctrlKey: true, isComposing: true });
  fireEvent.keyDown(editor, { key: "Enter", ctrlKey: true, shiftKey: true });
  fireEvent.keyDown(editor, { key: "Enter", metaKey: true, altKey: true });
  expect(create).not.toHaveBeenCalled();
  fireEvent.keyDown(editor, { key: "Enter", metaKey: true });
  await waitFor(() => expect(create).toHaveBeenCalledTimes(1));
});

test("Ctrl+Enter in the Description editor creates the ticket", async () => {
  const create = vi.fn().mockResolvedValue("T-KQ1");
  render(<Harness create={create} />);
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "From editor" },
  });
  fireEvent.keyDown(await focusedEditor(), { key: "Enter", ctrlKey: true });
  await waitFor(() => expect(create).toHaveBeenCalledTimes(1));
});

test("Ctrl+Enter chooses the highlighted slash menu block instead of creating", async () => {
  const create = vi.fn().mockResolvedValue("T-KQ1");
  render(<Harness create={create} />);
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Slash" },
  });
  const editor = await focusedEditor();
  fireEvent.keyDown(editor, { key: "/" });
  const combo = screen.getByRole("combobox", { name: "Description rich text" });
  fireEvent.keyDown(combo, { key: "Enter", ctrlKey: true });
  expect(screen.queryByRole("listbox", { name: "Insert block" })).toBeNull();
  expect(create).not.toHaveBeenCalled();
});

test("Create more keeps the dialog open, clears text, keeps properties, refocuses Title, and announces the reference", async () => {
  const create = vi
    .fn()
    .mockResolvedValueOnce("T-KQ1")
    .mockResolvedValueOnce("T-KQ2");
  render(
    <Harness
      create={create}
      navigation={{ project: "all", plan: "e1" }}
      plans={[{ id: "e1", name: "Sprint 1", archived: false, purpose: "" }]}
    />,
  );
  fireEvent.click(screen.getByRole("switch", { name: "Create more" }));
  const title = screen.getByRole("textbox", { name: "Title" });
  fireEvent.change(title, { target: { value: "First" } });
  // Focus is on the button that submitted, as it is for a real click.
  screen.getByRole("button", { name: "Create ticket" }).focus();
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await waitFor(() => expect(screen.getByText("Created T-KQ1")).toBeTruthy());
  // Said where it can be seen too, in the footer's note slot (list C-06).
  expect(screen.getByText("Created T-KQ1.")).toBeTruthy();
  expect(screen.getByRole("dialog", { name: "New ticket" })).toBeTruthy();
  expect(title).toHaveProperty("value", "");
  expect(document.activeElement).toBe(title);
  expect(screen.getByRole("button", { name: "Plan: Sprint 1" })).toBeTruthy();
  fireEvent.change(title, { target: { value: "Second" } });
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await waitFor(() => expect(create).toHaveBeenCalledTimes(2));
  expect(create.mock.calls.map((call) => [call[0], call[4], call[6]])).toEqual([
    ["First", "e1", true],
    ["Second", "e1", true],
  ]);
  const requestIds = create.mock.calls.map((call) => call[7]);
  expect(requestIds[0]).toEqual(expect.any(String));
  expect(requestIds[1]).toEqual(expect.any(String));
  expect(requestIds[0]).not.toBe(requestIds[1]);
});

test("retrying recovery cleanup after creation does not create a duplicate ticket", async () => {
  const recovery = recoveryBridge();
  const create = vi.fn().mockResolvedValue("T-KQ3");
  render(
    <DraftRecoveryProvider>
      <Harness create={create} />
    </DraftRecoveryProvider>,
  );
  fireEvent.change(await screen.findByRole("textbox", { name: "Title" }), {
    target: { value: "Created before cleanup failed" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await waitFor(() => expect(create).toHaveBeenCalledTimes(1));
  expect(await screen.findByText(/T-KQ3 was created/)).toBeTruthy();
  expect(create).toHaveBeenCalledTimes(1);

  const dialog = screen.getByRole("dialog", { name: "New ticket" });
  expect(screen.getByRole("button", { name: "Cancel" })).toHaveProperty(
    "disabled",
    true,
  );
  expect(screen.getByRole("button", { name: "Close" })).toHaveProperty(
    "disabled",
    true,
  );
  fireEvent.keyDown(dialog, { key: "Escape" });
  expect(screen.getByRole("dialog", { name: "New ticket" })).toBe(dialog);

  const finishCleanup = screen.getByRole("button", { name: "Finish cleanup" });
  expect(finishCleanup.getAttribute("aria-disabled")).toBeNull();
  fireEvent.click(finishCleanup);
  await waitFor(() => expect(recovery.getReleaseAttempts()).toBe(2));
  expect(create).toHaveBeenCalledTimes(1);
});

test("a failed creation scrolls its error into view so Retry safely is explained", async () => {
  recoveryBridge({ failFirstRelease: false });
  const scrolled = vi.fn();
  const original = Element.prototype.scrollIntoView;
  Element.prototype.scrollIntoView = scrolled;
  try {
    const create = vi.fn().mockRejectedValue(new Error("response lost"));
    render(
      <DraftRecoveryProvider>
        <Harness create={create} />
      </DraftRecoveryProvider>,
    );
    fireEvent.change(await screen.findByRole("textbox", { name: "Title" }), {
      target: { value: "Fails" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toMatch(/Retry safely/);
    await waitFor(() => expect(scrolled).toHaveBeenCalled());
    expect(scrolled.mock.instances).toContain(alert);
  } finally {
    Element.prototype.scrollIntoView = original as typeof scrolled;
  }
});

test("a lost-response submission reuses its request ID and follow choice after remount", async () => {
  const recovery = recoveryBridge({ failFirstRelease: false });
  const accepted = new Map<
    string,
    { fingerprint: string; reference: string }
  >();
  let loseFirstResponse = true;
  const create = vi.fn(
    async (
      title: string,
      body: string,
      status: string,
      project: string | null,
      plan: string | null,
      tags: string[],
      _keepOpen: boolean,
      requestId?: string,
      followCreated?: boolean,
    ) => {
      const fingerprint = JSON.stringify([
        title,
        body,
        status,
        project,
        plan,
        tags,
        followCreated,
      ]);
      if (requestId) {
        const previous = accepted.get(requestId);
        if (previous) {
          if (previous.fingerprint !== fingerprint)
            throw new Error(
              "Submission ID conflicts with its original payload",
            );
          return previous.reference;
        }
      }
      const reference = `T-KQ${accepted.size + 1}`;
      if (requestId) accepted.set(requestId, { fingerprint, reference });
      if (requestId && loseFirstResponse) {
        loseFirstResponse = false;
        throw new Error("Ticket was committed but its response was lost");
      }
      return reference;
    },
  );
  const first = render(
    <DraftRecoveryProvider>
      <Harness create={create} />
    </DraftRecoveryProvider>,
  );
  fireEvent.change(await screen.findByRole("textbox", { name: "Title" }), {
    target: { value: "Created before restart" },
  });
  fireEvent.click(screen.getByRole("switch", { name: "Create more" }));
  await waitFor(() => expect(recovery.records.has("new-ticket")).toBe(true));
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  expect(
    await screen.findByText(/Retry safely: it never creates a second ticket/),
  ).toBeTruthy();
  expect(recovery.records.get("new-ticket")?.payload).toMatchObject({
    title: "Created before restart",
    requestId: expect.any(String),
    followCreated: true,
  });
  first.unmount();

  localStorage.setItem(
    "ticketd.preferences",
    JSON.stringify({
      theme: "system",
      openTickets: "split",
      ticketLayout: "list",
      sidebar: "auto",
      ticketRows: "detailed",
      followCreated: false,
    }),
  );
  render(
    <DraftRecoveryProvider>
      <Harness create={create} />
    </DraftRecoveryProvider>,
  );
  expect(await screen.findByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Created before restart",
  );
  expect(
    screen
      .getByRole("switch", { name: "Create more" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  fireEvent.click(screen.getByRole("button", { name: "Retry safely" }));
  await waitFor(() => expect(create).toHaveBeenCalledTimes(2));
  await waitFor(() =>
    expect(recovery.records.get("new-ticket")?.payload).toBeNull(),
  );
  expect(create.mock.calls[0]?.[7]).toEqual(create.mock.calls[1]?.[7]);
  expect(create.mock.calls[0]?.[7]).toEqual(expect.any(String));
  expect(create.mock.calls.map((call) => call[8])).toEqual([true, true]);
  expect(create.mock.calls.map((call) => call[6])).toEqual([true, true]);
  expect(accepted.size).toBe(1);
});

test.each([false, true])(
  "editing an uncertain submission waits for durable saving (save fails: %s)",
  async (saveFails) => {
    const recovery = recoveryBridge({ failFirstRelease: false });
    const create = vi
      .fn()
      .mockRejectedValueOnce(new Error("The response was lost"))
      .mockResolvedValueOnce("T-KQ2");
    render(
      <DraftRecoveryProvider>
        <Harness create={create} />
      </DraftRecoveryProvider>,
    );
    const title = await screen.findByRole("textbox", { name: "Title" });
    fireEvent.change(title, { target: { value: "Preserve my draft" } });
    fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
    expect(
      await screen.findByText(/Retry safely: it never creates a second ticket/),
    ).toBeTruthy();
    expect(title).toHaveProperty("disabled", true);
    const originalId = create.mock.calls[0]?.[7];

    fireEvent.click(screen.getByRole("button", { name: "Edit draft" }));
    expect(screen.getByText(/earlier ticket may already exist/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Keep retrying" }));
    expect(title).toHaveProperty("disabled", true);
    expect(recovery.records.get("new-ticket")?.payload).toMatchObject({
      requestId: originalId,
    });

    fireEvent.click(screen.getByRole("button", { name: "Edit draft" }));
    const invokeNormally = answers.invoke.getMockImplementation()!;
    let saveStarted = false;
    let finishSave: () => void = () => {};
    const saving = new Promise<void>((resolve, reject) => {
      finishSave = saveFails
        ? () => reject(new Error("Draft save failed"))
        : resolve;
    });
    answers.invoke.mockImplementation(async (command, args) => {
      if (command === "retain_draft") {
        saveStarted = true;
        await saving;
      }
      return invokeNormally(command, args);
    });
    fireEvent.click(screen.getByRole("button", { name: "Edit as new ticket" }));
    await waitFor(() => expect(saveStarted).toBe(true));
    expect(title).toHaveProperty("disabled", true);
    expect(create).toHaveBeenCalledTimes(1);
    finishSave();
    if (saveFails) {
      expect(
        await screen.findByText(/original submission can still be retried/),
      ).toBeTruthy();
      expect(title).toHaveProperty("disabled", true);
      expect(recovery.records.get("new-ticket")?.payload).toMatchObject({
        requestId: originalId,
      });
      expect(
        screen.queryByRole("button", { name: "Create ticket" }),
      ).toBeNull();
      expect(create).toHaveBeenCalledTimes(1);
      return;
    }
    await waitFor(() => expect(title).toHaveProperty("disabled", false));
    expect(title).toHaveProperty("value", "Preserve my draft");
    expect(recovery.records.get("new-ticket")?.payload).not.toHaveProperty(
      "requestId",
    );
    expect(recovery.records.get("new-ticket")?.payload).not.toHaveProperty(
      "followCreated",
    );
    expect(create).toHaveBeenCalledTimes(1);
    fireEvent.change(title, { target: { value: "Corrected draft" } });
    fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
    await waitFor(() => expect(create).toHaveBeenCalledTimes(2));
    expect(create.mock.calls[1]?.[7]).not.toBe(originalId);
  },
);

test.each(["", "p"])(
  "a recovered ticket in %s keeps its named status while Workspace columns are unavailable",
  async (project) => {
    const recovery = recoveryBridge({ failFirstRelease: false });
    recovery.records.set("new-ticket", {
      owner: "new-ticket",
      kind: "draft",
      revision: 1,
      markdown: [],
      payload: {
        title: "Film the reel",
        body: "",
        status: "In progress",
        projectStatus: "scheduled",
        project,
        plan: "",
        tags: [],
        restored: true,
      },
    });
    const create = vi.fn().mockResolvedValue("T-AX1");
    render(
      <WorkspaceStatusColumns value={undefined}>
        <DraftRecoveryProvider>
          <Harness
            create={create}
            projects={[
              {
                id: "p",
                name: "Studio",
                path: "",
                paths: [],
                status_source: "workspace",
              },
            ]}
          />
        </DraftRecoveryProvider>
      </WorkspaceStatusColumns>,
    );
    await screen.findByDisplayValue("Film the reel");
    fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
    await waitFor(() => expect(create).toHaveBeenCalledOnce());
    expect(create.mock.calls[0]?.[9].projectStatus).toBe("scheduled");
  },
);

test("closing an empty recovered submission preserves its request identity", async () => {
  const recovery = recoveryBridge({ failFirstRelease: false });
  const requestId = crypto.randomUUID();
  recovery.records.set("new-ticket", {
    owner: "new-ticket",
    kind: "draft",
    revision: 1,
    markdown: [],
    payload: {
      title: "",
      body: "",
      status: "Todo",
      project: "",
      plan: "",
      tags: [],
      restored: true,
      requestId,
      followCreated: true,
    },
  });
  const first = render(
    <DraftRecoveryProvider>
      <Harness create={vi.fn()} />
    </DraftRecoveryProvider>,
  );
  await screen.findByRole("textbox", { name: "Title" });
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  await waitFor(() =>
    expect(recovery.records.get("new-ticket")?.payload).toMatchObject({
      requestId,
    }),
  );
  first.unmount();
  render(
    <DraftRecoveryProvider>
      <Harness create={vi.fn()} />
    </DraftRecoveryProvider>,
  );
  expect(
    await screen.findByRole("button", { name: "Retry safely" }),
  ).toBeTruthy();
});

test("a new tag is created from the typed words, lower case, and toggled off again", async () => {
  render(<Harness create={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Tags: none" }));
  fireEvent.change(screen.getByLabelText("Search tags…"), {
    target: { value: "Bug" },
  });
  fireEvent.click(await screen.findByRole("option", { name: "Create “Bug”" }));
  expect(screen.getByRole("button", { name: "Tags: bug" })).toBeTruthy();
  fireEvent.click(screen.getByRole("option", { name: "bug" }));
  expect(screen.getByRole("button", { name: "Tags: none" })).toBeTruthy();
});

test("an unclassified draft announces that it has no tags", async () => {
  const fallback = answers.invoke.getMockImplementation();
  answers.invoke.mockImplementation(async (command, args) =>
    command === "ticket_tag_vocabulary"
      ? {
          groups: [{ id: "type", name: "Type" }],
          tags: [{ id: "bug", name: "bug", group_id: "type" }],
          read_only: false,
        }
      : fallback?.(command, args),
  );
  render(<Harness create={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: /^Tags:/ }));
  const empty = await screen.findByRole("option", { name: "No type" });
  expect(empty.getAttribute("aria-checked")).toBe("true");
  expect(screen.getByRole("button", { name: "Tags: none" })).toBeTruthy();
});

test("a retained draft uses the last staged member of a new group and clears all its members", async () => {
  const recovery = recoveryBridge({ failFirstRelease: false });
  recovery.records.set("new-ticket", {
    owner: "new-ticket",
    kind: "draft",
    revision: 1,
    markdown: [],
    payload: {
      title: "Draft",
      body: "",
      status: "Todo",
      project: "",
      plan: "",
      tags: ["bug", "urgent", "design"],
      restored: true,
    },
  });
  const fallback = answers.invoke.getMockImplementation();
  answers.invoke.mockImplementation(async (command, args) =>
    command === "ticket_tag_vocabulary"
      ? {
          groups: [{ id: "type", name: "Type" }],
          tags: ["bug", "design"].map((name) => ({
            id: name,
            name,
            group_id: "type",
          })),
          read_only: false,
        }
      : fallback?.(command, args),
  );
  const create = vi.fn(async () => "T-KQ1");
  render(
    <DraftRecoveryProvider>
      <Harness create={create} />
    </DraftRecoveryProvider>,
  );
  fireEvent.click(await screen.findByRole("button", { name: /^Tags:/ }));
  const empty = await screen.findByRole("option", { name: "No type" });
  expect(
    screen.getByRole("option", { name: "design" }).getAttribute("aria-checked"),
  ).toBe("true");
  fireEvent.click(empty);
  expect(screen.getByRole("button", { name: "Tags: urgent" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await waitFor(() =>
    expect(create).toHaveBeenCalledWith(
      "Draft",
      "",
      "Todo",
      null,
      null,
      ["urgent"],
      false,
      expect.any(String),
      true,
      {},
    ),
  );
});

test("existing tags are offered in the list and stay there with a check", async () => {
  answers.tags = ["alpha", "beta"];
  render(<Harness create={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Tags: none" }));
  fireEvent.click(await screen.findByRole("option", { name: "alpha" }));
  expect(screen.getByRole("button", { name: "Tags: alpha" })).toBeTruthy();
  expect(
    screen.getByRole("option", { name: "alpha" }).getAttribute("aria-checked"),
  ).toBe("true");
});

test("Searching blockers waits 300 ms before appearing in DraftBlockerPicker", async () => {
  vi.useFakeTimers();
  try {
    let resolveSearch!: (items: never[]) => void;
    const base = answers.invoke.getMockImplementation()!;
    answers.invoke.mockImplementation(async (command, args) => {
      if (command === "search_tickets")
        return new Promise((resolve) => {
          resolveSearch = resolve;
        });
      return base(command, args);
    });
    render(<Harness create={vi.fn()} />);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    fireEvent.click(screen.getByRole("button", { name: "Blocked by: none" }));
    act(() => void vi.advanceTimersByTime(299));
    expect(screen.queryByText("Searching blockers…")).toBeNull();
    expect(screen.queryByText("No matches")).toBeNull();

    act(() => void vi.advanceTimersByTime(1));
    expect(screen.getByText("Searching blockers…")).toBeTruthy();

    await act(async () => resolveSearch([]));
    expect(screen.queryByText("Searching blockers…")).toBeNull();
    expect(screen.getByText("No matches")).toBeTruthy();
  } finally {
    vi.useRealTimers();
  }
});

test("only current search results can become draft blockers", async () => {
  vi.useFakeTimers();
  try {
    const alpha = ticketFor("T-KQ12", { title: "Alpha" });
    const bravo = ticketFor("T-KQ13", { title: "Bravo" });
    const suggestions = Array.from({ length: 10 }, (_, i) =>
      ticketFor(`T-RX${i + 1}`, { title: `Suggestion ${i + 1}` }),
    );
    const trashed = ticketFor("T-KQ14", { title: "In Trash", trashed: true });
    const lookups: {
      query: unknown;
      resolve: (tickets: Ticket[]) => void;
      reject: (error: Error) => void;
    }[] = [];
    const base = answers.invoke.getMockImplementation()!;
    answers.invoke.mockImplementation(async (command, args) => {
      if (command === "show_ticket") return bravo;
      if (command === "search_tickets")
        return new Promise<Ticket[]>((resolve, reject) => {
          lookups.push({ query: args?.query, resolve, reject });
        });
      return base(command, args);
    });
    const advance = () => act(() => vi.advanceTimersByTimeAsync(150));
    render(<Harness create={vi.fn()} />);
    await act(() => vi.advanceTimersByTimeAsync(0));
    fireEvent.click(screen.getByRole("button", { name: "Blocked by: none" }));
    const input = screen.getByRole("combobox", { name: "Blocked by choices" });
    const type = (value: string) =>
      fireEvent.change(input, { target: { value } });
    const alphaRow = () => screen.queryByRole("option", { name: /Alpha/ });
    const expectUnchosen = () => {
      const stale = alphaRow();
      if (stale) fireEvent.click(stale);
      expect(
        screen.getByRole("button", { name: "Blocked by: none" }),
      ).toBeTruthy();
      fireEvent.keyDown(input, { key: "Enter" });
      expect(
        screen.getByRole("button", { name: "Blocked by: none" }),
      ).toBeTruthy();
      expect(alphaRow()).toBeNull();
    };

    await advance();
    await act(async () => lookups[0]!.resolve([...suggestions, trashed]));
    expect(lookups[0]!.query).toBe("");
    expect(screen.getAllByRole("option")).toHaveLength(10);
    type("Alpha");
    await advance();
    await act(async () => lookups[1]!.resolve([alpha]));
    expect(alphaRow()).toBeTruthy();

    type("Bravo");
    expectUnchosen();
    await advance();
    await act(async () => lookups[2]!.reject(new Error("Lookup unavailable")));
    expectUnchosen();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expectUnchosen();
    await advance();
    await act(async () => lookups[3]!.resolve([bravo, trashed]));
    fireEvent.click(screen.getByRole("option", { name: /Bravo/ }));
    expect(
      screen.getByRole("button", { name: "Blocked by: T-KQ13" }),
    ).toBeTruthy();
    expect(screen.queryByRole("option", { name: /In Trash/ })).toBeNull();

    type("Alpha");
    expect(alphaRow()).toBeNull();
    await advance();
    type("t-kq13");
    await advance();
    await act(async () =>
      lookups[5]!.resolve([
        ticketFor("T-KQ11", { title: "Mentions T-KQ13" }),
        bravo,
      ]),
    );
    await act(async () => lookups[4]!.resolve([alpha]));
    expect(alphaRow()).toBeNull();
    expect(screen.getAllByRole("option").map((row) => row.textContent)).toEqual(
      ["T-KQ13Bravo", "T-KQ11Mentions T-KQ13"],
    );
    type("No matches");
    fireEvent.click(
      screen.getByRole("option", { name: /T-KQ13.*Selected blocker/ }),
    );
    expect(
      screen.getByRole("button", { name: "Blocked by: none" }),
    ).toBeTruthy();
  } finally {
    vi.useRealTimers();
  }
});

test("new ticket keeps type field values across recovery and submits them with the ticket after clearing its type and Project", async () => {
  recoveryBridge({ failFirstRelease: false });
  const fallback = answers.invoke.getMockImplementation();
  answers.invoke.mockImplementation(async (command, args) =>
    command === "workflow_setup"
      ? {
          ticket_types: [
            {
              id: "bug",
              name: "Bug",
              color: "red",
              icon: "Bug",
              about: "",
              description: "",
              agent_id: null,
              instructions: "",
            },
          ],
        }
      : fallback?.(command, args),
  );
  const create = vi
    .fn()
    .mockRejectedValueOnce(new Error("The response was lost"))
    .mockResolvedValue("T-AX1");
  const project: Project = {
    id: "studio",
    name: "Studio",
    path: "",
    paths: [],
    fields: [
      {
        id: "shade",
        name: "Shade",
        type: "text",
        on_cards: false,
        types: ["bug"],
        position: 0,
        options: [],
      },
      {
        id: "confirmed",
        name: "Confirmed",
        type: "checkbox",
        on_cards: false,
        types: ["bug"],
        position: 1,
        options: [],
      },
    ],
  };
  const view = () => (
    <DraftRecoveryProvider>
      <Harness
        create={create}
        navigation={{ project: "studio", plan: "" }}
        projects={[project]}
      />
    </DraftRecoveryProvider>
  );
  const first = render(view());
  fireEvent.change(await screen.findByRole("textbox", { name: "Title" }), {
    target: { value: "Fix print colors" },
  });
  expect(screen.queryByRole("button", { name: "Shade: Empty" })).toBeNull();
  fireEvent.click(await screen.findByRole("button", { name: "Type: No type" }));
  fireEvent.click(await screen.findByRole("option", { name: "Bug" }));
  fireEvent.click(screen.getByRole("button", { name: "Shade: Empty" }));
  const field = await screen.findByRole("textbox", { name: "Shade" });
  fireEvent.change(field, { target: { value: "Blue" } });
  fireEvent.keyDown(field, { key: "Enter" });
  fireEvent.click(screen.getByRole("button", { name: "Confirmed: Empty" }));
  fireEvent.click(await screen.findByRole("option", { name: "No" }));
  await waitFor(() =>
    expect(
      answers.invoke.mock.calls.some(
        ([command, args]) =>
          command === "retain_draft" &&
          JSON.stringify(args).includes('"confirmed":false'),
      ),
    ).toBe(true),
  );
  first.unmount();

  render(view());
  expect(
    await screen.findByRole("button", { name: "Shade: Blue" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Type: Bug" }));
  fireEvent.click(await screen.findByRole("option", { name: "No type" }));
  fireEvent.click(screen.getByRole("button", { name: "Project: Studio" }));
  fireEvent.click(await screen.findByRole("option", { name: "No project" }));
  fireEvent.click(screen.getByRole("button", { name: "Shade: Blue" }));
  const kept = await screen.findByRole("textbox", { name: "Shade" });
  expect(kept).toHaveProperty("value", "Blue");
  fireEvent.change(kept, { target: { value: "" } });
  fireEvent.keyDown(kept, { key: "Enter" });
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  fireEvent.click(await screen.findByRole("button", { name: "Retry safely" }));
  await waitFor(() => expect(create).toHaveBeenCalledTimes(2));
  expect(create.mock.calls[0]?.[3]).toBeNull();
  expect(create.mock.calls[0]?.[9].fields).toEqual({
    shade: null,
    confirmed: false,
  });
  expect(create.mock.calls[1]).toEqual(create.mock.calls[0]);
});

test("a new typed ticket shows and writes the configured workflow start", async () => {
  const fallback = answers.invoke.getMockImplementation();
  answers.invoke.mockImplementation(async (command, args) =>
    command === "workflow_setup"
      ? {
          ticket_types: [
            {
              id: "bug",
              name: "Bug",
              icon: "Bug",
              color: "red",
              workflow_id: "fixing",
              about: "",
              description: "",
              agent_id: null,
              instructions: "",
            },
          ],
          workflows: [
            {
              id: "fixing",
              name: "Bug Fixing",
              about: "",
              project_id: null,
              copy_of: null,
              steps: [
                {
                  id: "new",
                  name: "New",
                  kind: "Todo",
                  color: "neutral",
                  default: true,
                  start: false,
                },
                {
                  id: "triage",
                  name: "Needs triage",
                  kind: "In progress",
                  color: "orange",
                  default: true,
                  start: true,
                },
                {
                  id: "done",
                  name: "Fixed",
                  kind: "Done",
                  color: "green",
                  default: true,
                  start: false,
                },
              ],
            },
          ],
          follows: [
            {
              project_id: null,
              ticket_type_id: "bug",
              workflow_id: "fixing",
              choice: null,
            },
          ],
        }
      : fallback?.(command, args),
  );
  const create = vi.fn().mockResolvedValue("T-KQ1");
  render(<Harness create={create} />);
  fireEvent.click(await screen.findByRole("button", { name: "Type: No type" }));
  fireEvent.click(screen.getByRole("option", { name: "Bug" }));
  expect(
    screen.getByRole("button", { name: "Status: Needs triage" }),
  ).toBeTruthy();
  fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
    target: { value: "Missing attachment" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
  await waitFor(() => expect(create).toHaveBeenCalledOnce());
  expect(create.mock.calls[0]?.[2]).toBe("In progress");
  expect(create.mock.calls[0]?.[9]).toEqual({
    projectStatus: "triage",
    ticketType: "bug",
  });
});

const workflowSteps = (prefix: string, names: [string, string]) =>
  names.map((name, index) => ({
    id: `${prefix}-${name}`,
    name,
    kind: "Todo",
    color: "neutral",
    default: index === 0,
    start: index === 1,
  }));

test.each([
  ["a Project's own copy", "p", "copy-Sorting"],
  ["a Workflow chosen for the Project", "q", "other-Queued"],
  ["no Project", "", "shared-Confirmed"],
])(
  "a new ticket shows and sends the start of the Workflow core follows: %s",
  async (_, project, start) => {
    const flow = (
      id: string,
      owner: string | null,
      names: [string, string],
    ) => ({
      id,
      name: id,
      about: "",
      project_id: owner,
      copy_of: owner && "shared",
      steps: workflowSteps(id, names),
    });
    const follow = (project_id: string | null, workflow_id: string) => ({
      project_id,
      ticket_type_id: "bug",
      workflow_id,
      choice: null,
    });
    const fallback = answers.invoke.getMockImplementation();
    answers.invoke.mockImplementation(async (command, args) =>
      command === "workflow_setup"
        ? {
            ticket_types: [
              {
                id: "bug",
                name: "Bug",
                icon: "bug",
                color: "red",
                about: "",
                description: "",
                agent_id: null,
                instructions: "",
                workflow_id: "shared",
              },
            ],
            workflows: [
              flow("shared", null, ["New", "Confirmed"]),
              flow("copy", "p", ["New", "Sorting"]),
              flow("other", null, ["New", "Queued"]),
            ],
            follows: [
              follow(null, "shared"),
              follow("p", "copy"),
              follow("q", "other"),
            ],
          }
        : fallback?.(command, args),
    );
    const create = vi.fn().mockResolvedValue("T-KQ1");
    render(
      <Harness
        create={create}
        navigation={{ project: project || "all", plan: "" }}
        projects={["p", "q"].map((id) => ({
          id,
          name: id,
          path: "/w",
          paths: ["/w"],
          status_source: "workspace" as const,
        }))}
      />,
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Type: No type" }),
    );
    fireEvent.click(screen.getByRole("option", { name: "Bug" }));
    const shown = start.split("-")[1]!;
    expect(
      screen.getByRole("button", { name: `Status: ${shown}` }),
    ).toBeTruthy();
    fireEvent.change(screen.getByRole("textbox", { name: "Title" }), {
      target: { value: "Crash" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Create ticket" }));
    await waitFor(() => expect(create).toHaveBeenCalled());
    expect(create.mock.calls[0]?.[9].projectStatus).toBe(start);
  },
);

test("New ticket names the Agent that starts first, and no other", async () => {
  answers.invoke.mockImplementation(async (command) => {
    if (command === "step_automations")
      return [
        {
          step_id: "builtin-todo",
          step: "Todo",
          workflow_id: "w",
          workflow: "Bug Fixing",
          agent: "tess",
          access: "read",
          on: true,
          others: [],
        },
      ];
    if (command === "agent_list")
      return [
        {
          id: "tess",
          name: "Tess",
          handle: "tess",
          handle_ambiguous: false,
          avatar: "T",
          description: "",
          instructions: "",
          preferences: "",
          runs_with: { harness: "claude-code", model: null },
          advisers: [],
        },
      ];
    if (command === "draft_retentions") return [];
    if (command === "draft_cutover_pending") return false;
    if (command === "search_tags") return [];
    if (command === "ticket_tag_vocabulary")
      return { groups: [], tags: [], read_only: false };
    return null;
  });
  render(<Harness create={async () => "T-1"} />);
  expect(
    await screen.findByText(
      "Follows Bug Fixing. Starts at Todo, where Tess starts by itself.",
    ),
  ).toBeDefined();
});
