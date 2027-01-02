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
import { TemplatesPage } from "./TemplatesPage";

const { invoke, open, save } = vi.hoisted(() => ({
  invoke: vi.fn(),
  open: vi.fn(),
  save: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open, save }));
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

const file = JSON.stringify({
  ticketd: "template",
  format: 1,
  name: "Mori ships",
  version: 2,
  author: "Mori",
  types: [{ name: "Bug" }],
});

const link = "https://mori.invalid/team";

const usedPreview = {
  name: "Mori ships",
  basis: "reviewed",
  project: null,
  added: [{ part: "types", name: "Bug", detail: null }],
  existing: [],
  unavailable: [],
  conflicts: [],
  omitted: [],
  setup: null,
  examples: [],
};

/** The bridge, with the kept templates it remembers. */
function bridge(
  opened: unknown = { kind: "read", file },
  library: string[] = [],
) {
  let kept: { id: string; file: string }[] = [];
  invoke.mockImplementation(async (command, args) => {
    switch (command) {
      case "template_library":
        return library;
      case "saved_templates":
        return kept;
      case "template_drafts":
        return [];
      case "workflow_setup":
        return { ticket_types: [], workflows: [], follows: [] };
      case "open_template_file":
        return opened;
      case "template_from":
        return {
          file,
          found: [{ kind: "link", text: link, places: ["Agent guide"] }],
        };
      case "keep_template":
        kept = [{ id: "kept", file: (args as { file: string }).file }];
        return "kept";
      case "delete_saved_template":
        kept = [];
        return null;
      case "write_template_file":
        return null;
      case "workflow_counts":
        return { ticket_types: {} };
      case "preview_template":
        return usedPreview;
      case "use_template":
        return { kind: "applied", id: "used", preview: usedPreview };
      case "agents_questions":
        return [];
      case "agent_list":
        return [];
      default:
        throw new Error(`Unexpected command ${command}`);
    }
  });
}

const page = () =>
  render(
    <TestReads>
      <StatusLineRegion>
        <TemplatesPage />
      </StatusLineRegion>
    </TestReads>,
  );

/** Saving your whole setup waits behind the bar's quiet button. */
async function saveFromTheBar() {
  fireEvent.keyDown(
    await screen.findByRole("button", { name: "Your templates" }),
    { key: "Enter" },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Save as template…" }),
  );
}

const sent = (name: string) =>
  invoke.mock.calls
    .filter(([command]) => command === name)
    .map(([, args]) => args);

test("saving leaves a private text out until it is checked, then puts the file under Yours", async () => {
  bridge();
  page();
  await saveFromTheBar();
  const dialog = screen.getByRole("dialog");
  const box = await within(dialog).findByRole("checkbox", {
    name: `Keep ${link}`,
  });
  expect((box as HTMLInputElement).checked).toBe(false);
  expect(within(dialog).getByText(/can miss something private/)).toBeTruthy();
  expect(sent("template_from").at(-1)).toMatchObject({
    source: { kind: "everything" },
    name: "My setup",
    author: "Not given",
    keep: [],
  });

  fireEvent.click(box);
  await vi.waitFor(() =>
    expect(sent("template_from").at(-1)).toMatchObject({ keep: [link] }),
  );
  expect(sent("keep_template")).toEqual([]);
  const saving = within(dialog).getByRole("button", { name: "Save template" });
  await vi.waitFor(() => expect(saving.getAttribute("aria-busy")).toBeNull());
  fireEvent.click(saving);
  expect(
    await screen.findByRole("button", { name: /Mori ships/ }),
  ).toBeTruthy();
  expect(sent("keep_template")).toEqual([{ file }]);
});

test("a file that still holds an unchecked text is never saved", async () => {
  bridge();
  page();
  await saveFromTheBar();
  const dialog = screen.getByRole("dialog");
  const box = await within(dialog).findByRole("checkbox", {
    name: `Keep ${link}`,
  });
  fireEvent.click(box);
  const saving = within(dialog).getByRole("button", { name: "Save template" });
  await vi.waitFor(() => {
    expect(sent("template_from").at(-1)).toMatchObject({ keep: [link] });
    expect(saving.getAttribute("aria-busy")).toBeNull();
  });

  const answer = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (command, args) => {
    if (command === "template_from") throw new Error("The disk is full");
    return answer(command, args);
  });
  fireEvent.click(box);
  const retry = await within(dialog).findByRole("button", { name: /Retry/ });
  fireEvent.click(saving);
  fireEvent.submit(saving.closest("form")!);
  expect(sent("keep_template")).toEqual([]);

  invoke.mockImplementation(answer);
  fireEvent.click(retry);
  await vi.waitFor(() =>
    expect(within(dialog).queryByRole("button", { name: /Retry/ })).toBeNull(),
  );
  await vi.waitFor(() => expect(saving.getAttribute("aria-busy")).toBeNull());
  fireEvent.click(saving);
  await vi.waitFor(() => expect(sent("keep_template")).toHaveLength(1));
  expect(sent("template_from").at(-1)).toMatchObject({ keep: [] });
});

test("an opened file adds nothing until it is kept; yours can be shared, deleted and brought back", async () => {
  bridge();
  open.mockResolvedValue("/tmp/mori.ticketd.json");
  save.mockResolvedValue("/tmp/out.ticketd.json");
  page();
  fireEvent.click(await screen.findByRole("button", { name: "Open a file…" }));
  fireEvent.click(screen.getByRole("button", { name: "Choose a file…" }));
  expect(await screen.findByText(/Nothing was added yet/)).toBeTruthy();
  expect(sent("keep_template")).toEqual([]);
  expect(sent("use_template")).toEqual([]);

  fireEvent.click(screen.getByRole("button", { name: "Keep this template" }));
  // The page of the kept one replaces the opened file's.
  await vi.waitFor(() =>
    expect(screen.queryByText(/Nothing was added yet/)).toBeNull(),
  );
  const more = await screen.findByRole("button", {
    name: "More for Mori ships",
  });
  fireEvent.keyDown(more, { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: "Share file…" }));
  await vi.waitFor(() =>
    expect(sent("write_template_file")).toEqual([
      { path: "/tmp/out.ticketd.json", file },
    ]),
  );

  fireEvent.keyDown(more, { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: "Delete" }));
  await vi.waitFor(() => expect(sent("delete_saved_template")).toHaveLength(1));
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
  await vi.waitFor(() => expect(sent("keep_template")).toHaveLength(2));
  expect(
    await screen.findByRole("button", { name: /Mori ships/ }),
  ).toBeTruthy();
});

test("after an opened file is added, the ready page stands in its place", async () => {
  bridge();
  open.mockResolvedValue("/tmp/mori.ticketd.json");
  page();
  fireEvent.click(await screen.findByRole("button", { name: "Open a file…" }));
  fireEvent.click(screen.getByRole("button", { name: "Choose a file…" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Use this template" }),
  );
  const dialog = screen.getByRole("dialog");
  // The button adds only what has been previewed.
  await within(dialog).findByRole("button", { name: "What it adds" });
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Use in Workspace" }),
  );

  expect(
    await screen.findByRole("heading", { name: "Your setup is ready" }),
  ).toBeTruthy();
  expect(screen.queryByText(/Nothing was added yet/)).toBeNull();
  expect(screen.queryByText(/Opened from/)).toBeNull();
  expect(screen.queryByText(/Added to Workspace ·/)).toBeNull();
});

test("an opened file offers ticketd's own templates under it", async () => {
  const builtIn = JSON.stringify({
    ticketd: "template",
    format: 1,
    name: "DevOps",
    version: 1,
    author: "ticketd",
    types: [{ name: "Release" }],
  });
  bridge(undefined, [builtIn]);
  open.mockResolvedValue("/tmp/mori.ticketd.json");
  page();
  fireEvent.click(await screen.findByRole("button", { name: "Open a file…" }));
  fireEvent.click(screen.getByRole("button", { name: "Choose a file…" }));
  const more = await screen.findByRole("region", { name: "More from ticketd" });

  fireEvent.click(within(more).getByRole("button", { name: /DevOps/ }));

  expect(screen.queryByText(/Nothing was added yet/)).toBeNull();
  expect(screen.getByRole("radio", { name: "Release" })).toBeTruthy();
  // One of ticketd's can be customized and shared, and not deleted.
  expect(screen.getByRole("button", { name: "Customize" })).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("button", { name: "More for DevOps" }), {
    key: "Enter",
  });
  expect(
    await screen.findByRole("menuitem", { name: "Share file…" }),
  ).toBeTruthy();
  expect(screen.queryByRole("menuitem", { name: "Delete" })).toBeNull();
});

test.each([
  [
    { kind: "newer", message: "This file needs a newer ticketd: format 2." },
    "a.ticketd.json needs a newer ticketd",
    "Check for updates",
  ],
  [
    {
      kind: "refused",
      message: "The template file is damaged.",
      details: "EOF",
    },
    "Couldn’t open a.ticketd.json",
    null,
  ],
])("a file that can't be opened says why", async (opened, title, button) => {
  bridge(opened);
  open.mockResolvedValue("/tmp/a.ticketd.json");
  page();
  fireEvent.click(await screen.findByRole("button", { name: "Open a file…" }));
  fireEvent.click(screen.getByRole("button", { name: "Choose a file…" }));
  expect(await screen.findByText(title)).toBeTruthy();
  expect(screen.getByText(new RegExp(opened.message))).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: "Check for updates" }) !== null,
  ).toBe(button !== null);
  expect(screen.queryByText(/Nothing was added yet/)).toBeNull();
});

test("keeping an opened file that was added keeps its Undo", async () => {
  bridge();
  open.mockResolvedValue("/tmp/again.ticketd.json");
  page();
  const openFile = async () => {
    fireEvent.click(
      await screen.findByRole("button", { name: "Open a file…" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Choose a file…" }));
  };
  await openFile();
  fireEvent.click(
    await screen.findByRole("button", { name: "Use this template" }),
  );
  const dialog = screen.getByRole("dialog");
  await within(dialog).findByRole("button", { name: "What it adds" });
  fireEvent.click(
    within(dialog).getByRole("button", { name: "Use in Workspace" }),
  );
  await screen.findByRole("heading", { name: "Your setup is ready" });
  fireEvent.click(screen.getByRole("button", { name: "Templates" }));

  await openFile();
  expect(await screen.findByText("Added to Workspace")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Keep this template" }));
  await screen.findByText("Kept under Yours");

  expect(screen.getByText("Added to Workspace")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
});
