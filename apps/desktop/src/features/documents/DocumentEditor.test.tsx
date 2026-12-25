// @vitest-environment jsdom
import { BookOpen } from "lucide-react";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import type { ReactElement } from "react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { DocumentEditor } from "./DocumentEditor";
import { documents } from "./api";
import { TickingChanges } from "@/test/ticking-changes";
import { TestReads } from "@/lib/workspace-reads/testing";
import { deferred } from "@/lib/workspace-reads/test-support";
import { syncReview } from "@/lib/sync-review-api";
import { StatusLineRegion } from "@/components/ui/status-line";

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
// The Document picker's list (cmdk) scrolls the highlighted row into view.
Element.prototype.scrollIntoView ??= () => {};
vi.mock("@/lib/sync-review-api", () => ({
  syncReview: {
    conflicts: vi.fn(async () => []),
    versions: vi.fn(async () => []),
    version: vi.fn(),
    restore: vi.fn(),
  },
}));
const renderEditor = (ui: ReactElement) =>
  render(<TickingChanges>{ui}</TickingChanges>);
const choose = async (name: string) => {
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Document actions" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name }));
};
vi.mock("./api", () => ({
  documents: {
    save: vi.fn(),
    show: vi.fn(),
    version: vi.fn(),
    setTrashed: vi.fn(),
    links: vi.fn().mockResolvedValue([[], []]),
    row: vi.fn(),
    tag: vi.fn(),
    setTagGroupValue: vi.fn(),
    createTicket: vi.fn(),
    linkMarkdown: vi.fn(),
    recent: vi.fn(),
    search: vi.fn(),
  },
}));
vi.mock("@/features/markdown/LazyMarkdownEditor", () => ({
  LazyMarkdownEditor: ({
    value,
    onChange,
    onEscape,
    focusRequest = 0,
  }: {
    value: string;
    onChange: (value: string) => void;
    onEscape?: () => void;
    focusRequest?: number;
  }) => (
    <textarea
      aria-label="Your thought"
      data-focus-request={focusRequest}
      value={value}
      onChange={(event) => onChange(event.target.value)}
      onKeyDown={(event) => {
        if (event.key === "Escape") onEscape?.();
      }}
    />
  ),
}));
/** The stored Document differs from what the editor last saw. */
const outside = (document: Awaited<ReturnType<typeof documents.show>>) => {
  vi.mocked(documents.show).mockResolvedValue(document);
  vi.mocked(documents.version).mockResolvedValue(["outside", document.trashed]);
};
const emptyRow = {
  id: "d1",
  heading: "",
  plans: [],
  tickets: [],
  tags: [] as string[],
};
beforeEach(() => {
  vi.mocked(documents.links).mockResolvedValue([[], []]);
  vi.mocked(documents.row).mockResolvedValue(emptyRow);
  vi.mocked(documents.version).mockRejectedValue(new Error("unconfigured"));
});
afterEach(() => {
  vi.useRealTimers();
  cleanup();
  clearMocks();
  vi.resetAllMocks();
});
it("exports the saved Document identity with the current reader draft", async () => {
  const initial = {
    id: "d1",
    title: "Report",
    body: "Saved body.",
    summary: "Saved summary.",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  vi.mocked(documents.version).mockResolvedValue([initial.updated_at, false]);
  const exportRequest = vi.fn();
  mockIPC((command, args) => {
    if (command === "plugin:dialog|open") return "/sharing";
    if (command === "export_markdown_with_files") {
      exportRequest(args);
      return {
        format_version: 1,
        status: "complete",
        directory: "/sharing/ticketd-export-1",
        markdown_path: "content.md",
        manifest_path: "manifest.json",
        document_tags: ["release"],
        attachments: [],
      };
    }
  });

  renderEditor(<DocumentEditor initial={initial} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByRole("textbox", { name: "Your thought" }), {
    target: { value: "Draft body." },
  });
  fireEvent.change(screen.getByRole("textbox", { name: "Summary" }), {
    target: { value: "  Draft summary. " },
  });
  await choose("Export Markdown with files…");
  await screen.findByRole("dialog", { name: "Export complete" });

  expect(exportRequest).toHaveBeenCalledExactlyOnceWith({
    source: {
      kind: "document_content",
      id: "d1",
      body: "Draft body.",
    },
    output: "/sharing",
  });
});

it("lets an empty Capture close without creating a Document", async () => {
  const close = vi.fn();
  renderEditor(<DocumentEditor initial={null} onClose={close} />);
  expect(screen.getByText("Kept in Documents")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
  expect(documents.save).not.toHaveBeenCalled();
});

it("returns keyboard Done and Escape to Edit without taking newer focus", async () => {
  const initial = {
    id: "d1",
    title: "Focus fixture",
    body: "Read this after editing.",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  vi.mocked(documents.version).mockResolvedValue([initial.updated_at, false]);
  const user = userEvent.setup();
  renderEditor(
    <>
      <button>Another control</button>
      <DocumentEditor initial={initial} onClose={vi.fn()} />
    </>,
  );
  const edit = screen.getByRole("button", { name: "Edit" });
  edit.focus();
  await user.keyboard("{Enter}");
  const done = await screen.findByRole("button", { name: "Done editing" });
  done.focus();
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(edit);
  expect(screen.getByText(initial.body)).toBeTruthy();

  await user.keyboard("{Enter}");
  const nextDone = await screen.findByRole("button", { name: "Done editing" });
  const other = screen.getByRole("button", { name: "Another control" });
  other.focus();
  fireEvent.click(nextDone, { detail: 0 });
  expect(document.activeElement).toBe(other);

  edit.focus();
  await user.keyboard("{Enter}");
  const editor = screen.getByRole("textbox", { name: "Your thought" });
  editor.focus();
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(edit);
});

it("opens a saved Document in modal Capture, autosaves edits, and closes on Escape", async () => {
  vi.useFakeTimers();
  const initial = {
    id: "d1",
    title: "Everyday workflow",
    body: "Original instructions",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  vi.mocked(documents.save).mockResolvedValue({
    ...initial,
    title: "Team workflow",
    body: "Use one Type tag.",
    updated_at: "later",
  });
  const close = vi.fn();
  renderEditor(
    <>
      <button>Open guide</button>
      <DocumentEditor
        initial={initial}
        modalCapture={{ title: "Workflow guide", icon: BookOpen }}
        onClose={close}
      />
    </>,
  );

  const dialog = screen.getByRole("dialog", { name: "Workflow guide" });
  expect(screen.queryByRole("button", { name: "Open guide" })).toBeNull();
  const title = screen.getByRole("textbox", { name: "Title" });
  const body = screen.getByRole("textbox", { name: "Your thought" });
  expect(title).toHaveProperty("value", "Everyday workflow");
  expect(body).toHaveProperty("value", "Original instructions");
  expect(screen.getByText("Kept in Documents")).toBeTruthy();
  expect(
    screen.getByRole("status", { name: "Document save status" }).textContent,
  ).toBe("Saved");

  fireEvent.change(title, { target: { value: "Team workflow" } });
  fireEvent.change(body, { target: { value: "Use one Type tag." } });
  await tick(400);
  expect(documents.save).toHaveBeenCalledExactlyOnceWith(
    "d1",
    "Team workflow",
    "Use one Type tag.",
    true,
    "now",
    expect.any(String),
    undefined,
  );
  expect(
    screen.getByRole("status", { name: "Document save status" }).textContent,
  ).toBe("Saved");

  fireEvent.keyDown(dialog, { key: "Escape" });
  await tick(0);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(close).toHaveBeenCalledOnce();
});
it("runs a modal Capture header action only after the draft saves", async () => {
  vi.useFakeTimers();
  const initial = {
    id: "d1",
    title: "Instructions for files",
    body: "Attach before and after screenshots.",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  vi.mocked(documents.save)
    .mockRejectedValueOnce({ code: "disk_full", message: "disk full" })
    .mockResolvedValueOnce({ ...initial, body: "Include screenshots." });
  const openDocument = vi.fn();
  renderEditor(
    <DocumentEditor
      initial={initial}
      modalCapture={{
        title: "Instructions",
        icon: BookOpen,
        metadata: "Agents read these right before attaching files.",
        readOnlyTitle: true,
        headerActions: (afterSave) => (
          <button type="button" onClick={() => afterSave(openDocument)}>
            Open in Documents
          </button>
        ),
      }}
      onClose={vi.fn()}
    />,
  );

  expect(screen.getByText(initial.title)).toBeTruthy();
  expect(screen.queryByRole("textbox", { name: "Title" })).toBeNull();
  expect(
    screen.getByText("Agents read these right before attaching files."),
  ).toBeTruthy();
  fireEvent.change(screen.getByRole("textbox", { name: "Your thought" }), {
    target: { value: "Include screenshots." },
  });
  const action = screen.getByRole("button", { name: "Open in Documents" });
  fireEvent.click(action);
  await tick(0);
  expect(screen.getByText(/Couldn't save the Document/)).toBeTruthy();
  expect(openDocument).not.toHaveBeenCalled();

  fireEvent.click(action);
  await tick(0);
  expect(openDocument).toHaveBeenCalledExactlyOnceWith({
    ...initial,
    body: "Include screenshots.",
  });
  expect(documents.save).toHaveBeenCalledTimes(2);
  expect(vi.mocked(documents.save).mock.calls[1]).toEqual(
    vi.mocked(documents.save).mock.calls[0],
  );
  expect(screen.getByRole("dialog", { name: "Instructions" })).toBeTruthy();
});

it("saves a checklist toggle while reading a Document", async () => {
  vi.useFakeTimers();
  const document = {
    id: "d1",
    title: null,
    body: "# Release\n\n- [ ] Verify the build",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  const body = "# Release\n\n- [x] Verify the build";
  vi.mocked(documents.version).mockResolvedValue([document.updated_at, false]);
  vi.mocked(documents.save).mockResolvedValue({ ...document, body });
  renderEditor(<DocumentEditor initial={document} onClose={vi.fn()} />);

  fireEvent.click(screen.getByRole("checkbox", { name: "Verify the build" }));
  expect(
    screen.getByRole("checkbox", { name: "Verify the build", checked: true }),
  ).toBeTruthy();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(vi.mocked(documents.save).mock.calls[0]?.[2]).toBe(body);
});

it("tells a capture it is saved to Documents once it has text", async () => {
  vi.mocked(documents.save).mockResolvedValue({
    id: "d1",
    title: null,
    body: "A thought",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  });
  renderEditor(<DocumentEditor initial={null} onClose={vi.fn()} />);
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "A thought" },
  });
  const status = await screen.findByText("Saved");
  expect(status.querySelector("svg")).toBeTruthy();
  expect(screen.queryByText("Saved on this computer")).toBeNull();
});
it("keeps a failed capture open and retries the same request before returning", async () => {
  vi.mocked(documents.save)
    .mockRejectedValueOnce({ code: "disk_full", message: "disk full" })
    .mockResolvedValueOnce({
      id: "d1",
      title: null,
      body: "A thought",
      created_at: "now",
      updated_at: "now",
      trashed: false,
    });
  const close = vi.fn();
  renderEditor(<DocumentEditor initial={null} onClose={close} />);
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "A thought" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  await screen.findByText(/Couldn't save the Document/);
  expect(close).not.toHaveBeenCalled();
  fireEvent.click(screen.getByText("Retry"));
  await waitFor(() => expect(documents.save).toHaveBeenCalledTimes(2));
  expect(vi.mocked(documents.save).mock.calls[0]).toEqual(
    vi.mocked(documents.save).mock.calls[1],
  );
  await screen.findByText("Saved");
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
});
it("after a failed capture save, closing explains the risk and can discard", async () => {
  // DR-08: closing never waits on a save that cannot succeed.
  vi.useFakeTimers();
  const pendingSave = deferred<Awaited<ReturnType<typeof documents.save>>>();
  const failure = {
    code: "workspace_read_only",
    message: "workspace database error: attempt to write a readonly database",
  };
  vi.mocked(documents.save)
    .mockReturnValueOnce(pendingSave.promise)
    .mockRejectedValue(failure);
  const close = vi.fn();
  renderEditor(<DocumentEditor initial={null} onClose={close} />);
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "A thought" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(documents.save).toHaveBeenCalledOnce();
  // The debounce can expire after the rejection, before React commits the notice.
  await act(async () => {
    pendingSave.reject(failure);
    await vi.advanceTimersByTimeAsync(400);
  });
  expect(documents.save).toHaveBeenCalledOnce();
  vi.useRealTimers();
  expect(
    await screen.findByText(
      "The workspace is read-only, so nothing changed. Your draft is still here.",
    ),
  ).toBeTruthy();
  expect(close).not.toHaveBeenCalled();
  // Without draft recovery the draft would be lost, so Cancel asks instead of hanging.
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  fireEvent.click(
    await screen.findByRole("button", { name: "Discard and close" }),
  );
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
  expect(documents.save).toHaveBeenCalledOnce();
});
it("notices saved changes beneath a focused draft and offers reload", async () => {
  vi.useFakeTimers();
  const original = {
    id: "d1",
    title: null,
    body: "Original",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  vi.mocked(documents.save).mockRejectedValue("offline");
  outside({
    ...original,
    body: "Changed externally",
  });
  renderEditor(<DocumentEditor initial={original} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  const editor = screen.getByLabelText("Your thought");
  editor.focus();
  fireEvent.change(editor, { target: { value: "Local draft" } });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(documents.show).toHaveBeenCalled();
  expect(editor).toHaveProperty("value", "Local draft");
  expect(document.activeElement).toBe(editor);
  expect(screen.getByText(/Saved content changed/)).toBeTruthy();
  const writes = vi.mocked(documents.save).mock.calls.length;
  fireEvent.click(screen.getByRole("button", { name: "Compare and resolve" }));
  await act(async () => {
    await import("./CompareDialog");
  });
  const comparison = screen.getByRole("dialog", { name: COMPARE });
  const passage = within(comparison).getByRole("region", {
    name: "Opening text",
  });
  expect(passage.textContent).toContain("Changed externally");
  expect(passage.textContent).toContain("Local draft");
  fireEvent.click(
    within(comparison).getByRole("button", { name: "Keep editing" }),
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(editor).toHaveProperty("value", "Local draft");
  expect(documents.save).toHaveBeenCalledTimes(writes);
  fireEvent.click(screen.getByRole("button", { name: "Reload saved content" }));
  expect(editor).toHaveProperty("value", "Changed externally");
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  expect(editor).toHaveProperty("value", "Local draft");
});

const COMPARE = "Compare your draft with the saved Document";
async function openCompare() {
  fireEvent.click(screen.getByRole("button", { name: "Compare and resolve" }));
  await act(async () => {
    await import("./CompareDialog");
  });
  return screen.getByRole("dialog", { name: COMPARE });
}
async function saveConflictingDraft() {
  const comparison = await openCompare();
  fireEvent.click(within(comparison).getByRole("button", { name: "Save" }));
}
it("preserves an unrelated saved title when saving over a conflicting body", async () => {
  vi.useFakeTimers();
  const original = {
    id: "d1",
    title: "Original title",
    body: "Original",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  vi.mocked(documents.save)
    .mockRejectedValueOnce("offline")
    .mockResolvedValueOnce({
      ...original,
      title: "External title",
      body: "Draft",
    });
  outside({
    ...original,
    title: "External title",
    body: "External body",
  });
  renderEditor(<DocumentEditor initial={original} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Draft" },
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  await saveConflictingDraft();
  await act(async () => {});
  expect(vi.mocked(documents.save).mock.calls[1]?.slice(1, 4)).toEqual([
    "External title",
    "Draft",
    false,
  ]);
});
it("suggests only the current ticket and lets it be removed before capture", async () => {
  vi.mocked(documents.save).mockResolvedValue({
    id: "d1",
    title: null,
    body: "Thought",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  });
  renderEditor(
    <DocumentEditor initial={null} onClose={vi.fn()} currentTicket="T-KQ12" />,
  );
  fireEvent.click(
    screen.getByRole("button", { name: "Remove connection to T-KQ12" }),
  );
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Thought" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  await waitFor(() => expect(documents.save).toHaveBeenCalled());
  expect(vi.mocked(documents.save).mock.calls[0]?.[2]).toBe("Thought");
});
it("inserts a link to a Document chosen by title into the draft", async () => {
  vi.mocked(documents.version).mockResolvedValue(["now", false]);
  vi.mocked(documents.recent).mockResolvedValue([
    { id: "d9", heading: "Release plan" } as never,
  ]);
  renderEditor(
    <DocumentEditor
      initial={{
        id: "d1",
        title: "Doc",
        body: "",
        created_at: "now",
        updated_at: "now",
        trashed: false,
      }}
      onClose={vi.fn()}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  await choose("Link a Document…");
  fireEvent.click(await screen.findByRole("option", { name: /Release plan/ }));
  await waitFor(() =>
    expect(
      (screen.getByLabelText("Your thought") as HTMLTextAreaElement).value,
    ).toBe("[Release plan](ticketd://document/d9)"),
  );
});
it("opens a connected ticket after saving a document draft", async () => {
  const document = {
    id: "d1",
    title: null,
    body: "Original",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  vi.mocked(documents.links).mockResolvedValue([
    [],
    [
      {
        source_id: "t1",
        target_id: "d1",
        source_kind: "ticket",
        target_kind: "document",
        source_label: "T-KQ4",
        target_label: "Document",
        source_trashed: false,
        target_trashed: false,
        passage: "Source",
      },
    ],
  ]);
  vi.mocked(documents.save).mockResolvedValue({ ...document, body: "Updated" });
  const open = vi.fn();
  renderEditor(
    <DocumentEditor initial={document} onClose={vi.fn()} onOpenTicket={open} />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Mentioned in 1 ticket" }),
  );
  await screen.findByText(/^From\s+T-KQ4$/);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Updated" },
  });
  fireEvent.click(screen.getByRole("button", { name: "T-KQ4" }));
  await waitFor(() => expect(open).toHaveBeenCalledWith("T-KQ4"));
  expect(vi.mocked(documents.save).mock.calls[0]?.[2]).toBe("Updated");
});

it("opens a trashed Document readably and restores it", async () => {
  const original = {
    id: "d1",
    title: "Context",
    body: "Preserved",
    created_at: "now",
    updated_at: "now",
    trashed: true,
  };
  vi.mocked(documents.setTrashed).mockResolvedValue({
    ...original,
    trashed: false,
  });
  renderEditor(<DocumentEditor initial={original} onClose={vi.fn()} />);
  // The Trash banner is a status the reader is told about.
  expect(
    screen
      .getAllByRole("status")
      .some((s) => s.textContent?.includes("In Trash")),
  ).toBe(true);
  expect(screen.getByText("Preserved")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Edit" })).toHaveProperty(
    "disabled",
    true,
  );
  expect(screen.queryByLabelText("Title")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Restore" }));
  await screen.findByRole("button", { name: "Document actions" });
  expect(documents.setTrashed).toHaveBeenCalledWith(
    "d1",
    false,
    expect.any(String),
  );
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  expect(screen.getByLabelText("Your thought")).toHaveProperty(
    "value",
    "Preserved",
  );
});
it("keeps capture typing unchanged while saving the suggested connection", async () => {
  let finishSave!: (
    document: Awaited<ReturnType<typeof documents.save>>,
  ) => void;
  vi.mocked(documents.save).mockReturnValue(
    new Promise((resolve) => {
      finishSave = resolve;
    }),
  );
  const close = vi.fn();
  renderEditor(
    <DocumentEditor initial={null} onClose={close} currentTicket="T-KQ12" />,
  );
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Thought" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  await waitFor(() => expect(documents.save).toHaveBeenCalled());
  expect(vi.mocked(documents.save).mock.calls[0]?.[2]).toBe(
    "Thought\n\n[T-KQ12](ticketd://ticket/T-KQ12)",
  );
  expect(
    (screen.getByLabelText("Your thought") as HTMLTextAreaElement).value,
  ).toBe("Thought");
  expect(close).not.toHaveBeenCalled();
  await act(async () => {
    finishSave({
      id: "d1",
      title: null,
      body: "Thought\n\n[T-KQ12](ticketd://ticket/T-KQ12)",
      created_at: "now",
      updated_at: "now",
      trashed: false,
    });
  });
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
});
it("removes a suggested connection after the first save", async () => {
  vi.mocked(documents.save).mockResolvedValue({
    id: "d1",
    title: null,
    body: "Thought",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  });
  renderEditor(
    <DocumentEditor initial={null} onClose={vi.fn()} currentTicket="T-KQ12" />,
  );
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Thought" },
  });
  await waitFor(() => expect(documents.save).toHaveBeenCalledTimes(1));
  fireEvent.click(
    screen.getByRole("button", { name: "Remove connection to T-KQ12" }),
  );
  await waitFor(() => expect(documents.save).toHaveBeenCalledTimes(2));
  expect(vi.mocked(documents.save).mock.calls[1]?.[2]).toBe("Thought");
});

it("saves a draft before opening the context graph without a dialog", async () => {
  const doc = {
    id: "d1",
    title: "Context",
    body: "Original",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  vi.mocked(documents.save).mockResolvedValue({ ...doc, body: "Draft" });
  const graph = vi.fn();
  renderEditor(
    <DocumentEditor initial={doc} onClose={vi.fn()} onOpenGraph={graph} />,
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByText("Original")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Draft" },
  });
  await choose("Open in graph");
  await waitFor(() => expect(graph).toHaveBeenCalledWith("d1"));
  expect(vi.mocked(documents.save).mock.calls[0]?.[2]).toBe("Draft");
});

it("opens the originating ticket from document details", async () => {
  const doc = {
    id: "d1",
    title: null,
    body: "Evidence",
    origin_brief: "Update",
    origin_ticket: "T-KQ3",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  const open = vi.fn();
  renderEditor(
    <DocumentEditor initial={doc} onClose={vi.fn()} onOpenTicket={open} />,
  );
  await choose("Details");
  fireEvent.click(
    await screen.findByRole("button", { name: "T-KQ3 · Update details" }),
  );
  await waitFor(() => expect(open).toHaveBeenCalledWith("T-KQ3"));
});

it("reads an untitled Document with its core heading and current save details", async () => {
  const doc = {
    id: "d1",
    title: null,
    heading: "First line",
    body: "First line\nMore",
    created_at: "created",
    updated_at: "before",
    trashed: false,
  };
  vi.mocked(documents.save).mockResolvedValue({
    ...doc,
    body: "Changed",
    heading: "Changed",
    updated_at: "after",
  });
  renderEditor(<DocumentEditor initial={doc} onClose={vi.fn()} />);
  expect(screen.getByRole("heading", { name: "First line" })).toBeTruthy();
  expect(screen.getAllByText(/before/).length).toBeGreaterThan(0);
  // Storage status stays in the metadata; local save feedback floats in Edit.
  expect(
    screen.getByRole("status", { name: "Document sync status" }).textContent,
  ).toBe("Saved on this computer");
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  expect(screen.getAllByText("Saved")).toHaveLength(1);
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Changed" },
  });
  await waitFor(() =>
    expect(screen.getAllByText(/after/).length).toBeGreaterThan(0),
  );
  expect(document.querySelector(".document-crumb-title")?.textContent).toBe(
    "Changed",
  );
});

it("consumes graph navigation after saving so later edits stay on the Document", async () => {
  vi.useFakeTimers();
  const doc = {
    id: "d1",
    title: "Context",
    body: "Original",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  vi.mocked(documents.save).mockImplementation(async (_id, _title, body) => ({
    ...doc,
    body: body ?? doc.body,
  }));
  const graph = vi.fn();
  renderEditor(
    <DocumentEditor initial={doc} onClose={vi.fn()} onOpenGraph={graph} />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "First" },
  });
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Document actions" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(screen.getByRole("menuitem", { name: "Open in graph" }));
  await act(async () => {});
  expect(graph).toHaveBeenCalledTimes(1);
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Second" },
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(400);
  });
  expect(graph).toHaveBeenCalledTimes(1);
});

it("requires a fresh comparison after a new body conflict and preserves saved title changes", async () => {
  vi.useFakeTimers();
  const doc = {
    id: "d1",
    title: "Original",
    body: "Original body",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  vi.mocked(documents.save)
    .mockRejectedValueOnce("offline")
    .mockResolvedValueOnce({
      ...doc,
      title: "External 3",
      body: "Local draft",
    });
  let polls = 0;
  vi.mocked(documents.version).mockImplementation(async () => [
    `poll-${++polls}`,
    false,
  ]);
  vi.mocked(documents.show)
    .mockResolvedValueOnce({
      ...doc,
      title: "External 1",
      body: "First saved body",
      updated_at: "first",
    })
    .mockResolvedValueOnce({
      ...doc,
      title: "External 2",
      body: "Second saved body",
      updated_at: "second",
    })
    .mockResolvedValue({
      ...doc,
      title: "External 3",
      body: "Second saved body",
      updated_at: "third",
    });
  renderEditor(<DocumentEditor initial={doc} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Local draft" },
  });
  await tick(2000);
  const comparison = await openCompare();
  expect(comparison.textContent).toContain("First saved body");
  await tick(2000);
  expect(screen.queryByRole("dialog", { name: COMPARE })).toBeNull();
  expect(documents.save).toHaveBeenCalledTimes(1);
  expect(screen.getByLabelText("Your thought")).toHaveProperty(
    "value",
    "Local draft",
  );

  const revised = await openCompare();
  expect(revised.textContent).toContain("Second saved body");
  await tick(2000);
  fireEvent.click(within(revised).getByRole("button", { name: "Save" }));
  await act(async () => {});
  expect(vi.mocked(documents.save).mock.calls[1]?.slice(1, 4)).toEqual([
    "External 3",
    "Local draft",
    false,
  ]);
  expect(vi.mocked(documents.save).mock.calls[1]?.[4]).toBe("third");
});

it("shows readable linked context and opens a Document referenced in its passage", async () => {
  vi.mocked(documents.links).mockResolvedValue([
    [],
    [
      {
        source_id: "source",
        target_id: "d1",
        source_kind: "document",
        target_kind: "document",
        source_label: "Source",
        target_label: "Current",
        source_trashed: false,
        target_trashed: false,
        passage: "See [related context](ticketd://document/related-id).",
      },
    ],
  ]);
  const open = vi.fn();
  renderEditor(
    <DocumentEditor
      initial={{
        id: "d1",
        title: "Current",
        body: "Body",
        created_at: "2026-11-04T00:00:00Z",
        updated_at: "2026-11-04T00:00:00Z",
        trashed: false,
      }}
      onClose={vi.fn()}
      onOpenDocument={open}
    />,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: /^Mentioned in 1 Document/ }),
  );
  const link = await screen.findByRole("button", { name: "related context" });
  expect(screen.queryByText(/ticketd:\/\/document/)).toBeNull();
  fireEvent.click(link);
  expect(open).toHaveBeenCalledWith("related-id");
  expect(
    screen.queryByRole("textbox", { name: "New ticket title" }),
  ).toBeNull();
  await choose("Create ticket from this");
  const titleInput = await screen.findByLabelText("New ticket title");
  expect(titleInput).toBeTruthy();
  const popover = screen.getByRole("dialog", {
    name: "Create ticket from this",
  });
  const footer = popover.querySelector('[data-slot="popover-footer"]');
  expect(footer?.getAttribute("data-variant")).toBe("actions");
  expect(
    footer
      ?.querySelector('[data-slot="popover-footer-trailing"]')
      ?.contains(
        within(popover).getByRole("button", { name: "Create ticket" }),
      ),
  ).toBe(true);
  fireEvent.change(titleInput, { target: { value: "Follow up" } });
  const clear = within(popover).getByRole("button", { name: "Clear" });
  expect(
    footer
      ?.querySelector('[data-slot="popover-footer-leading"]')
      ?.contains(clear),
  ).toBe(true);
  clear.focus();
  fireEvent.click(clear);
  expect((titleInput as HTMLInputElement).value).toBe("");
  expect(document.activeElement).toBe(titleInput);
});

it("keeps the ticket title focused while creation is pending and retries the same request", async () => {
  const user = userEvent.setup();
  const initial = {
    id: "d1",
    title: "Report",
    body: "Body",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  let rejectCreation: (reason: Error) => void = () => {};
  const first = new Promise<never>((_, reject) => {
    rejectCreation = reject;
  });
  vi.mocked(documents.createTicket)
    .mockReturnValueOnce(first)
    .mockResolvedValueOnce({ reference: "T-KQ1" });
  const openTicket = vi.fn();
  renderEditor(
    <DocumentEditor
      initial={initial}
      onClose={vi.fn()}
      onOpenTicket={openTicket}
    />,
  );
  await choose("Create ticket from this");
  const popover = screen.getByRole("dialog", {
    name: "Create ticket from this",
  });
  const title = within(popover).getByRole("textbox", {
    name: "New ticket title",
  });
  const clear = within(popover).getByRole("button", { name: "Clear" });
  const submit = within(popover).getByRole("button", { name: "Create ticket" });
  fireEvent.change(title, { target: { value: "Follow up" } });
  expect(document.activeElement).toBe(title);
  await user.keyboard("{Enter}");
  expect(clear).toHaveProperty("disabled", true);
  expect(title).toHaveProperty("disabled", false);
  expect(title).toHaveProperty("readOnly", true);
  expect(document.activeElement).toBe(title);
  expect(submit.getAttribute("aria-busy")).toBe("true");
  fireEvent.click(clear);
  await user.keyboard("{Escape}");
  expect(screen.getByRole("dialog", { name: "Create ticket from this" })).toBe(
    popover,
  );
  expect(title).toHaveProperty("value", "Follow up");
  expect(openTicket).not.toHaveBeenCalled();

  await act(async () => rejectCreation(new Error("bridge disconnected")));
  expect(within(popover).getByRole("alert")).toBeTruthy();
  expect(clear).toHaveProperty("disabled", false);
  expect(title).toHaveProperty("readOnly", false);
  expect(document.activeElement).toBe(title);
  await user.keyboard("{Enter}");
  await waitFor(() => expect(openTicket).toHaveBeenCalledWith("T-KQ1"));
  const calls = vi.mocked(documents.createTicket).mock.calls;
  expect(calls).toHaveLength(2);
  expect(calls[0]).toEqual(calls[1]);
});

it("lists each connected item once, and keeps a Plan with no passage out of the mentions", async () => {
  const document = {
    id: "d1",
    title: "Spec",
    body: "x",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  const link = (source: string, target: string) => ({
    source_id: source,
    target_id: target,
    source_kind: source === "d1" ? "document" : "ticket",
    target_kind: target === "d1" ? "document" : "ticket",
    source_label: source === "d1" ? "Spec" : "T-KQ4",
    target_label: target === "d1" ? "Spec" : "T-KQ4",
    source_trashed: false,
    target_trashed: false,
    passage: "mention",
  });
  vi.mocked(documents.links).mockResolvedValue([
    [link("d1", "t4")],
    [
      link("t4", "d1"),
      {
        ...link("p1", "d1"),
        source_kind: "plan",
        source_label: "Roadmap",
        passage: "",
      },
    ],
  ]);
  renderEditor(<DocumentEditor initial={document} onClose={vi.fn()} />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Mentioned in 1 ticket" }),
  );
  await screen.findByRole("button", { name: /T-KQ4/ });
  expect(screen.getAllByRole("button", { name: /T-KQ4/ })).toHaveLength(1);
  expect(screen.queryByRole("button", { name: "Roadmap" })).toBeNull();
});

it("Edit shows the heading once: the title field holds it and the editor keeps the saved text", async () => {
  const doc = {
    id: "d1",
    title: null,
    heading: "Checkout spec",
    body: "# Checkout spec\n\nSee the flow.",
    created_at: "c",
    updated_at: "u",
    trashed: false,
  };
  renderEditor(<DocumentEditor initial={doc} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Checkout spec",
  );
  const editor = screen.getByLabelText("Your thought") as HTMLTextAreaElement;
  expect(editor.value).toBe("See the flow.");
  vi.mocked(documents.save).mockResolvedValue({
    ...doc,
    body: "# Checkout spec\n\nSee the new flow.",
  });
  fireEvent.change(editor, { target: { value: "See the new flow." } });
  await waitFor(() =>
    expect(vi.mocked(documents.save).mock.calls[0]?.[2]).toBe(
      "# Checkout spec\n\nSee the new flow.",
    ),
  );
});

const base = { id: "d1", created_at: "c", updated_at: "u", trashed: false };

it("shows the title once in Read: a body heading that repeats it is not rendered again", () => {
  const doc = {
    ...base,
    title: "Checkout spec",
    body: "# Checkout spec\n\nSee the flow.",
  };
  renderEditor(<DocumentEditor initial={doc} onClose={vi.fn()} />);
  expect(
    screen.getAllByRole("heading", { name: "Checkout spec", level: 1 }),
  ).toHaveLength(1);
  expect(screen.getByText("See the flow.")).toBeTruthy();
});

it("shows the title once in Read when the body's opening heading is the start of it", () => {
  const doc = {
    ...base,
    title: "Attachment review UI design",
    body: "# Attachment review UI\n\nSee the flow.",
  };
  renderEditor(<DocumentEditor initial={doc} onClose={vi.fn()} />);
  expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
  expect(
    screen.getByRole("heading", {
      level: 1,
      name: "Attachment review UI design",
    }),
  ).toBeTruthy();
  expect(screen.getByText("See the flow.")).toBeTruthy();
});

it("keeps the opening heading in the editor, and the saved Markdown whole, when it only starts the title", async () => {
  const doc = {
    ...base,
    title: "Attachment review UI design",
    body: "# Attachment review UI\n\nSee the flow.",
  };
  renderEditor(<DocumentEditor initial={doc} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  const editor = screen.getByLabelText("Your thought") as HTMLTextAreaElement;
  expect(editor.value).toBe("# Attachment review UI\n\nSee the flow.");
});

it("keeps a later body heading that starts the title, and an opening heading longer than it", () => {
  renderEditor(
    <DocumentEditor
      initial={{
        ...base,
        title: "Checkout spec",
        body: "Intro\n\n# Checkout\n\nText",
      }}
      onClose={vi.fn()}
    />,
  );
  expect(screen.getByRole("heading", { name: "Checkout" })).toBeTruthy();
  cleanup();
  renderEditor(
    <DocumentEditor
      initial={{
        ...base,
        title: "Checkout",
        body: "# Checkout spec\n\nText",
      }}
      onClose={vi.fn()}
    />,
  );
  expect(screen.getByRole("heading", { name: "Checkout spec" })).toBeTruthy();
});

it("keeps a body heading that differs from the explicit title", () => {
  const doc = { ...base, title: "Checkout spec", body: "# Overview\n\nText" };
  renderEditor(<DocumentEditor initial={doc} onClose={vi.fn()} />);
  expect(screen.getByRole("heading", { name: "Overview" })).toBeTruthy();
});

it("edits the title in place without repeating the heading as a placeholder", () => {
  const doc = {
    ...base,
    title: null,
    heading: "First line",
    body: "First line\nMore",
  };
  renderEditor(<DocumentEditor initial={doc} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  const title = screen.getByRole("textbox", { name: "Title" });
  expect(title.getAttribute("placeholder")).toBe("Title");
  expect(screen.queryByText("Optional title")).toBeNull();
});
const stored = {
  id: "d1",
  title: null,
  body: "Original",
  created_at: "now",
  updated_at: "now",
  trashed: false,
};
const tick = (ms: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
it("clears the conflict notice once the outside change is undone", async () => {
  vi.useFakeTimers();
  vi.mocked(documents.save).mockRejectedValueOnce("offline");
  vi.mocked(documents.save).mockResolvedValue({ ...stored, body: "Typed" });
  outside({ ...stored, body: "Outside" });
  renderEditor(<DocumentEditor initial={stored} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Typed" },
  });
  await tick(2400);
  expect(screen.getByText(/Saved content changed/)).toBeTruthy();
  vi.mocked(documents.version).mockResolvedValue(["undone", false]);
  vi.mocked(documents.show).mockResolvedValue(stored);
  await tick(2000);
  expect(screen.queryByText(/Saved content changed/)).toBeNull();
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Typed again" },
  });
  await tick(400);
  expect(vi.mocked(documents.save).mock.calls.length).toBeGreaterThan(1);
});
it("refreshes silently when an outside change arrives and nothing is unsaved", async () => {
  vi.useFakeTimers();
  outside({ ...stored, body: "Outside" });
  renderEditor(<DocumentEditor initial={stored} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  const editor = screen.getByLabelText("Your thought");
  editor.focus();
  await tick(2000);
  expect(screen.queryByText(/Saved content changed/)).toBeNull();
  expect(editor).toHaveProperty("value", "Outside");
});
it("marks what someone else saved while the Document was being read", async () => {
  vi.useFakeTimers();
  outside({ ...stored, body: `${stored.body}\n\nOutside` });
  renderEditor(<DocumentEditor initial={stored} onClose={vi.fn()} />);
  await tick(2000);
  expect(
    screen.getByText("Outside").closest("p")?.hasAttribute("data-changed"),
  ).toBe(true);
  expect(screen.getByRole("button", { name: "Next change" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  expect(screen.queryByRole("button", { name: "Next change" })).toBeNull();
});
it("lets the person close the changes bar", async () => {
  vi.useFakeTimers();
  outside({ ...stored, body: `${stored.body}\n\nOutside` });
  renderEditor(<DocumentEditor initial={stored} onClose={vi.fn()} />);
  await tick(2000);
  fireEvent.click(screen.getByRole("button", { name: "Dismiss changes" }));
  expect(screen.queryByRole("button", { name: "Next change" })).toBeNull();
});
it("sends the loaded revision and keeps the draft when the save is stale", async () => {
  vi.useFakeTimers();
  vi.mocked(documents.save).mockRejectedValueOnce({
    code: "conflict",
    message: "document 'd1' was changed elsewhere since it was loaded",
  });
  outside({ ...stored, body: "Via CLI", updated_at: "later" });
  renderEditor(<DocumentEditor initial={stored} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Typed" },
  });
  await tick(400);
  expect(vi.mocked(documents.save).mock.calls[0]?.[4]).toBe("now");
  expect(screen.getByText(/Saved content changed/)).toBeTruthy();
  expect(screen.getByLabelText("Your thought")).toHaveProperty(
    "value",
    "Typed",
  );
  vi.mocked(documents.save).mockResolvedValue({ ...stored, body: "Typed" });
  await saveConflictingDraft();
  await tick(0);
  expect(vi.mocked(documents.save).mock.calls[1]?.[4]).toBe("later");
});
it("asks again when the saved version changes before an overwrite succeeds", async () => {
  vi.useFakeTimers();
  const conflict = { code: "conflict", message: "Document revision changed" };
  vi.mocked(documents.save).mockRejectedValue(conflict);
  outside({ ...stored, body: "First competing version", updated_at: "first" });
  renderEditor(<DocumentEditor initial={stored} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  const input = screen.getByLabelText("Your thought");
  fireEvent.change(input, { target: { value: "Local edits" } });
  await tick(400);
  expect((await openCompare()).textContent).toContain(
    "First competing version",
  );

  vi.mocked(documents.show).mockResolvedValue({
    ...stored,
    body: "Newer competing version",
    updated_at: "second",
  });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await tick(0);
  expect(documents.save).toHaveBeenCalledTimes(2);
  expect(vi.mocked(documents.save).mock.calls[1]?.[4]).toBe("first");
  expect(input).toHaveProperty("value", "Local edits");
  const again = await openCompare();
  expect(again.textContent).toContain("Newer competing version");
  expect(again.textContent).not.toContain("First competing version");
  await tick(400);
  expect(documents.save).toHaveBeenCalledTimes(2);
});
it("drops a failed Trash request instead of replaying it on the next autosave", async () => {
  vi.useFakeTimers();
  vi.mocked(documents.setTrashed).mockRejectedValue("busy");
  vi.mocked(documents.save).mockResolvedValue({ ...stored, body: "More" });
  renderEditor(<DocumentEditor initial={stored} onClose={vi.fn()} />);
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Document actions" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(screen.getByRole("menuitem", { name: "Move to Trash" }));
  await tick(0);
  expect(documents.setTrashed).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "More" },
  });
  await tick(400);
  expect(documents.save).toHaveBeenCalledOnce();
  expect(documents.setTrashed).toHaveBeenCalledOnce();
});
it("ignores Back to work under the conflict notice instead of replaying it", async () => {
  vi.useFakeTimers();
  const close = vi.fn();
  vi.mocked(documents.save).mockRejectedValue("offline");
  outside({ ...stored, body: "Outside" });
  renderEditor(<DocumentEditor initial={stored} onClose={close} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Draft" },
  });
  await tick(2400);
  fireEvent.click(screen.getByRole("button", { name: "Back to work" }));
  fireEvent.click(screen.getByRole("button", { name: "Reload saved content" }));
  await tick(1000);
  expect(close).not.toHaveBeenCalled();
});
it("restores a Document trashed elsewhere without resending the unsaved draft", async () => {
  vi.useFakeTimers();
  vi.mocked(documents.save).mockRejectedValue("document is in Trash");
  outside({ ...stored, trashed: true });
  vi.mocked(documents.setTrashed).mockResolvedValue({
    ...stored,
    trashed: false,
  });
  renderEditor(<DocumentEditor initial={stored} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Draft" },
  });
  await tick(400);
  expect(documents.save).toHaveBeenCalledOnce();
  await tick(2000);
  fireEvent.click(screen.getByRole("button", { name: "Restore" }));
  await tick(0);
  expect(documents.setTrashed).toHaveBeenCalledOnce();
});
it("does not report a conflict after saving a whitespace-only title", async () => {
  vi.useFakeTimers();
  const titled = { ...stored, title: "Doc" };
  vi.mocked(documents.save).mockResolvedValue({ ...stored, title: null });
  outside({ ...stored, title: null });
  renderEditor(<DocumentEditor initial={titled} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  screen.getByLabelText("Title").focus();
  fireEvent.change(screen.getByLabelText("Title"), {
    target: { value: "   " },
  });
  await tick(400);
  expect(vi.mocked(documents.save).mock.calls[0]?.[1]).toBeNull();
  await tick(2000);
  expect(screen.queryByText(/Saved content changed/)).toBeNull();
  fireEvent.change(screen.getByLabelText("Title"), {
    target: { value: "New" },
  });
  await tick(400);
  expect(documents.save).toHaveBeenCalledTimes(2);
});
it("shows a derived heading once in the reader", () => {
  renderEditor(
    <DocumentEditor
      initial={{
        ...stored,
        heading: "Meeting notes",
        body: "# Meeting notes\n\nAgenda",
      }}
      onClose={vi.fn()}
    />,
  );
  expect(
    screen.getAllByRole("heading", { name: "Meeting notes" }),
  ).toHaveLength(1);
  expect(screen.getByText("Agenda")).toBeTruthy();
});
it("says nothing is saved and explains a blocked Back to work while the conflict notice is up", async () => {
  vi.useFakeTimers();
  const close = vi.fn();
  vi.mocked(documents.save).mockRejectedValueOnce("offline");
  outside({ ...stored, body: "Outside" });
  renderEditor(<DocumentEditor initial={stored} onClose={close} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Typed" },
  });
  await tick(2400);
  expect(screen.getByRole("status").textContent).toContain("Unsaved draft");
  fireEvent.click(screen.getByRole("button", { name: "Back to work" }));
  expect(close).not.toHaveBeenCalled();
  const notice = screen
    .getAllByRole("alert")
    .find((alert) => alert.textContent?.includes("Saved content changed"))!;
  expect(document.activeElement).toBe(notice);
  expect(notice.textContent).toContain("Resolve the conflict before leaving.");
});
it("keeps Close in place through the pointer sequence that blurs the editor", async () => {
  vi.mocked(documents.save).mockResolvedValue({
    id: "d1",
    title: null,
    body: "A thought",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  });
  const close = vi.fn();
  renderEditor(<DocumentEditor initial={null} onClose={close} />);
  const editor = screen.getByLabelText("Your thought");
  fireEvent.change(editor, { target: { value: "A thought" } });
  const done = screen.getByRole("button", { name: "Close" });
  editor.focus();
  fireEvent.pointerDown(done);
  fireEvent.mouseDown(done);
  editor.blur();
  expect(screen.getByRole("button", { name: "Close" })).toBe(done);
  fireEvent.pointerUp(done);
  fireEvent.mouseUp(done);
  fireEvent.click(done);
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
});

it("asks the editor to take focus back after each conflict action (D2)", async () => {
  vi.useFakeTimers();
  const original = {
    id: "d1",
    title: "T",
    body: "Original",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  vi.mocked(documents.save).mockRejectedValue("offline");
  outside({ ...original, body: "Changed externally" });
  renderEditor(<DocumentEditor initial={original} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  const editor = screen.getByLabelText("Your thought");
  fireEvent.change(editor, { target: { value: "Local draft" } });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(editor.getAttribute("data-focus-request")).toBe("0");
  fireEvent.click(screen.getByRole("button", { name: "Reload saved content" }));
  expect(editor.getAttribute("data-focus-request")).toBe("1");
});

const doc = {
  id: "d1",
  title: "Checkout spec",
  body: "See T-KQ1 and T-KQ3.",
  created_at: "2026-11-04T00:00:00Z",
  updated_at: "2026-11-04T00:00:00Z",
  trashed: false,
};
it("shows the title once and edits it in place without a separate title field", () => {
  renderEditor(<DocumentEditor initial={doc} onClose={vi.fn()} />);
  expect(
    screen.getAllByRole("heading", { level: 1, name: "Checkout spec" }),
  ).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  expect(screen.queryByRole("heading", { level: 1 })).toBeNull();
  expect(screen.queryByLabelText("Optional title")).toBeNull();
  expect(screen.getByRole("textbox", { name: "Title" })).toHaveProperty(
    "value",
    "Checkout spec",
  );
});
it("offers one breadcrumb back and no second back button", () => {
  const close = vi.fn();
  renderEditor(
    <DocumentEditor initial={doc} onClose={close} backLabel="Back to Plan" />,
  );
  expect(screen.getAllByRole("button", { name: /^Back to/ })).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Back to Plan" }));
  expect(close).toHaveBeenCalledOnce();
});
it("keeps Link a Document, Create ticket and Open in graph in the menu in Read and Edit", async () => {
  vi.mocked(documents.version).mockResolvedValue([doc.updated_at, doc.trashed]);
  renderEditor(
    <DocumentEditor initial={doc} onClose={vi.fn()} onOpenGraph={vi.fn()} />,
  );
  const names = async () => {
    fireEvent.pointerDown(
      screen.getByRole("button", { name: "Document actions" }),
      { button: 0, ctrlKey: false },
    );
    const found = (await screen.findAllByRole("menuitem")).map(
      (item) => item.textContent,
    );
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    return ["Link a Document…", "Create ticket from this", "Open in graph"].map(
      (name) => found.includes(name),
    );
  };
  expect(await names()).toEqual([true, true, true]);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  expect(await names()).toEqual([true, true, true]);
});
it("quotes a passage shared by several connections once", async () => {
  const link = (target: string) => ({
    source_id: "d1",
    target_id: target,
    source_kind: "document",
    target_kind: "ticket",
    source_label: "Checkout spec",
    target_label: target,
    source_trashed: false,
    target_trashed: false,
    passage: "See T-KQ1 and T-KQ3.",
  });
  vi.mocked(documents.links).mockResolvedValue([
    [link("T-KQ1"), link("T-KQ3")],
    [],
  ]);
  renderEditor(<DocumentEditor initial={doc} onClose={vi.fn()} />);
  fireEvent.click(
    await screen.findByRole("button", { name: "Mentioned in 2 tickets" }),
  );
  await screen.findByRole("button", { name: "T-KQ1" });
  expect(screen.getAllByText(/See\s+T-KQ1/)).toHaveLength(2);
  // One row for the shared passage, naming both sources.
  expect(screen.getAllByText(/^From\s+T-KQ1, T-KQ3$/)).toHaveLength(1);
});

it("opens the Document's History from its actions, and says when it Needs review", async () => {
  vi.mocked(documents.version).mockResolvedValue([
    stored.updated_at,
    stored.trashed,
  ]);
  vi.mocked(syncReview.conflicts).mockResolvedValue([
    {
      kind: "document",
      id: "d1",
      reference: null,
      title: "Original",
      fields: ["body"],
      detected_at: "2026-11-11T18:41:00Z",
      read: false,
    },
  ]);
  renderEditor(<DocumentEditor initial={stored} onClose={vi.fn()} />);
  const notice = await screen.findByRole("region", { name: "Needs review" });
  expect(notice.textContent).toContain("Text was changed on two desktops.");
  expect(
    screen
      .getAllByRole("status")
      .some((status) => status.textContent === "Needs review"),
  ).toBe(true);
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Document actions" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "History…" }));
  expect(await screen.findByRole("dialog", { name: "History" })).toBeTruthy();
  expect(syncReview.versions).toHaveBeenCalledWith({
    kind: "document",
    id: "d1",
    source: "local",
  });
  expect(await screen.findByText("No earlier versions")).toBeTruthy();
});

it("shows the restored text at once after a History restore", async () => {
  vi.mocked(syncReview.versions).mockResolvedValue([
    {
      id: "7",
      timestamp: new Date(Date.now() - 3_600_000).toISOString(),
      device: null,
      changed: ["body"],
    },
  ]);
  vi.mocked(syncReview.version).mockResolvedValue({
    fields: [{ field: "body", value: "Earlier text", current: "Original" }],
  });
  vi.mocked(syncReview.restore).mockResolvedValue();
  // No workspace change is reported: the restore itself must refresh the editor.
  render(<DocumentEditor initial={stored} onClose={vi.fn()} />, {
    wrapper: TestReads,
  });
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Document actions" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "History…" }));
  await screen.findByText("Earlier text");
  outside({ ...stored, body: "Earlier text", updated_at: "later" });
  fireEvent.click(screen.getByRole("button", { name: "Restore" }));
  await waitFor(() =>
    expect(
      screen.getByLabelText<HTMLTextAreaElement>("Your thought").value,
    ).toBe("Earlier text"),
  );
});

// The Document's one-line summary: shown under the meta line, edited under the title.
const summarized = { ...stored, summary: "Ship the reader on Friday." };
const summaryField = () =>
  screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Summary" });
it("shows the summary under the meta line, and nothing when there is none", () => {
  const { container, unmount } = renderEditor(
    <DocumentEditor initial={summarized} onClose={vi.fn()} />,
  );
  const line = screen.getByText("Ship the reader on Friday.");
  const meta = container.querySelector(".document-meta");
  expect(
    meta &&
      meta.compareDocumentPosition(line) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  expect(screen.queryByRole("textbox", { name: "Summary" })).toBeNull();
  unmount();
  const { container: bare } = renderEditor(
    <DocumentEditor initial={stored} onClose={vi.fn()} />,
  );
  expect(bare.querySelector(".document-summary")).toBeNull();
  expect(screen.queryByRole("textbox", { name: "Summary" })).toBeNull();
});
it("offers a one-line field for the summary in Edit, even when empty", () => {
  renderEditor(<DocumentEditor initial={stored} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  expect(summaryField().placeholder).toBe("Add a one-line summary");
  expect(summaryField().value).toBe("");
});
it("wraps a long summary in a growing field and never takes a line break", () => {
  renderEditor(<DocumentEditor initial={summarized} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  // A text area, so the whole summary shows; a pasted line break becomes a space.
  expect(summaryField().tagName).toBe("TEXTAREA");
  fireEvent.change(summaryField(), { target: { value: "First line\nSecond" } });
  expect(summaryField().value).toBe("First line Second");
  const enter = fireEvent.keyDown(summaryField(), { key: "Enter" });
  expect(enter).toBe(false);
});
it("saves a typed summary with the loaded revision and leaves the title and body alone", async () => {
  vi.useFakeTimers();
  vi.mocked(documents.save).mockResolvedValue({ ...stored, summary: "New" });
  renderEditor(<DocumentEditor initial={summarized} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  expect(summaryField().value).toBe("Ship the reader on Friday.");
  fireEvent.change(summaryField(), { target: { value: "  New  " } });
  await tick(400);
  const call = vi.mocked(documents.save).mock.calls[0];
  expect(call?.slice(1, 5)).toEqual([null, null, false, "now"]);
  expect(call?.[6]).toBe("New");
});
it("does not send the summary when only the body changed", async () => {
  vi.useFakeTimers();
  vi.mocked(documents.save).mockResolvedValue(summarized);
  renderEditor(<DocumentEditor initial={summarized} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(screen.getByLabelText("Your thought"), {
    target: { value: "Typed" },
  });
  await tick(400);
  expect(vi.mocked(documents.save).mock.calls[0]?.[6]).toBeUndefined();
});
it("clears the summary with an empty value", async () => {
  vi.useFakeTimers();
  vi.mocked(documents.save).mockResolvedValue(stored);
  renderEditor(<DocumentEditor initial={summarized} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(summaryField(), { target: { value: "" } });
  await tick(400);
  expect(vi.mocked(documents.save).mock.calls[0]?.[6]).toBe("");
});
it("Enter leaves the summary field for the editor and saves nothing extra", async () => {
  vi.useFakeTimers();
  renderEditor(<DocumentEditor initial={stored} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  const editor = screen.getByLabelText("Your thought");
  const before = editor.getAttribute("data-focus-request");
  fireEvent.keyDown(summaryField(), { key: "Enter" });
  expect(editor.getAttribute("data-focus-request")).not.toBe(before);
  await tick(400);
  expect(documents.save).not.toHaveBeenCalled();
});
it("shows the usual notice when the summary was changed elsewhere, and keeps the draft", async () => {
  vi.useFakeTimers();
  vi.mocked(documents.save).mockRejectedValueOnce({
    code: "conflict",
    message: "document 'd1' was changed elsewhere since it was loaded",
  });
  outside({ ...summarized, summary: "Via CLI", updated_at: "later" });
  renderEditor(<DocumentEditor initial={summarized} onClose={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  fireEvent.change(summaryField(), { target: { value: "Mine" } });
  await tick(400);
  expect(screen.getByText(/Saved content changed/)).toBeTruthy();
  expect(summaryField().value).toBe("Mine");
  vi.mocked(documents.save).mockResolvedValue({ ...stored, summary: "Mine" });
  await saveConflictingDraft();
  await tick(0);
  const retry = vi.mocked(documents.save).mock.calls[1];
  expect(retry?.[4]).toBe("later");
  expect(retry?.[6]).toBe("Mine");
});
it("takes in a summary written elsewhere when nothing of the summary is unsaved", async () => {
  vi.useFakeTimers();
  outside({ ...stored, summary: "From the agent", updated_at: "later" });
  const { container } = renderEditor(
    <DocumentEditor initial={stored} onClose={vi.fn()} />,
  );
  await tick(2000);
  expect(container.querySelector(".document-summary")?.textContent).toBe(
    "From the agent",
  );
  expect(screen.queryByText(/Saved content changed/)).toBeNull();
});
it("keeps showing the summary of a Document in Trash", () => {
  renderEditor(
    <DocumentEditor
      initial={{ ...summarized, trashed: true }}
      onClose={vi.fn()}
    />,
  );
  expect(screen.getByText("Ship the reader on Friday.")).toBeTruthy();
});

it("changes and clears one saved Document group while keeping out-of-scope tags", async () => {
  const initial = {
    id: "d1",
    title: "Reader layout",
    body: "Notes on the reading column.",
    created_at: "now",
    updated_at: "now",
    trashed: false,
  };
  vi.mocked(documents.version).mockResolvedValue(["now", false]);
  let names = ["spec", "bug", "proposal"];
  const vocabulary = {
    groups: [
      { id: "kind", name: "Document kind", scope: ["documents"] },
      { id: "type", name: "Ticket type", scope: ["tickets"] },
    ],
    tags: [
      { id: "spec", name: "spec", group_id: "kind" },
      { id: "note", name: "note", group_id: "kind" },
      { id: "bug", name: "bug", group_id: "type" },
      { id: "proposal", name: "proposal", group_id: "type" },
    ],
    read_only: false,
  };
  mockIPC((command) =>
    command === "ticket_tag_vocabulary" ? vocabulary : undefined,
  );
  vi.mocked(documents.row).mockImplementation(async () => ({
    ...emptyRow,
    tags: names,
  }));
  let finishWrite!: () => void;
  const pendingWrite = new Promise<void>((resolve) => (finishWrite = resolve));
  vi.mocked(documents.setTagGroupValue).mockImplementation(
    async (_id, _group, previous, next) => {
      await pendingWrite;
      names = names.filter((name) => name !== previous);
      if (next) names.push(next);
      return names;
    },
  );
  const user = userEvent.setup();
  render(
    <StatusLineRegion>
      <DocumentEditor initial={initial} onClose={vi.fn()} />
    </StatusLineRegion>,
    { wrapper: TestReads },
  );
  await screen.findByRole("button", { name: "Remove tag spec" });
  const edit = screen.getByRole("button", { name: "Edit tags" });
  await user.click(edit);
  const search = screen.getByRole("combobox", { name: "Tag choices" });
  expect(document.activeElement).toBe(search);
  expect(screen.queryByText("Ticket type")).toBeNull();
  expect(
    (await screen.findByRole("option", { name: "bug" })).getAttribute(
      "aria-checked",
    ),
  ).toBe("true");
  expect(
    screen
      .getByRole("option", { name: "proposal" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  await user.type(search, "note");
  const readsBeforeWrite = vi.mocked(documents.row).mock.calls.length;
  let finishRefresh!: (row: typeof emptyRow) => void;
  vi.mocked(documents.row).mockImplementationOnce(
    () => new Promise((resolve) => (finishRefresh = resolve)),
  );
  await user.keyboard("{ArrowDown}{Enter}");
  expect(screen.getByText("Saving tags…")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Remove tag spec" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();

  await act(async () => finishWrite());
  // The write response updates the row and enables Undo while the shared
  // refresh is still pending.
  await screen.findByRole("button", { name: "Remove tag note" });
  await waitFor(() =>
    expect(documents.row).toHaveBeenCalledTimes(readsBeforeWrite + 1),
  );
  expect(screen.getByText("Set Document kind to note")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
  expect(screen.queryByText("Saving tags…")).toBeNull();
  await act(async () => finishRefresh({ ...emptyRow, tags: names }));
  expect(documents.setTagGroupValue).toHaveBeenLastCalledWith(
    "d1",
    "kind",
    "spec",
    "note",
  );
  expect(screen.queryByRole("button", { name: "Remove tag spec" })).toBeNull();
  await user.clear(search);
  await user.click(
    await screen.findByRole("option", { name: "No document kind" }),
  );
  await waitFor(() =>
    expect(
      screen.queryByRole("button", { name: "Remove tag note" }),
    ).toBeNull(),
  );
  expect(documents.setTagGroupValue).toHaveBeenLastCalledWith(
    "d1",
    "kind",
    "note",
    null,
  );
  expect(screen.getByRole("button", { name: "Remove tag bug" })).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "Remove tag proposal" }),
  ).toBeTruthy();
  await user.keyboard("{Escape}");
  await waitFor(() => expect(document.activeElement).toBe(edit));
  const undo = await screen.findByRole("button", { name: "Undo" });
  await user.click(undo);
  await screen.findByRole("button", { name: "Remove tag note" });
  expect(documents.setTagGroupValue).toHaveBeenLastCalledWith(
    "d1",
    "kind",
    null,
    "note",
  );
});

it("requires a fresh choice when an inline group removal loses a race", async () => {
  mockIPC((command) =>
    command === "ticket_tag_vocabulary"
      ? {
          groups: [{ id: "kind", name: "Kind", scope: ["documents"] }],
          tags: [
            { id: "spec", name: "spec", group_id: "kind" },
            { id: "note", name: "note", group_id: "kind" },
          ],
          read_only: false,
        }
      : undefined,
  );
  vi.mocked(documents.version).mockResolvedValue([doc.updated_at, false]);
  let tags = ["spec"];
  vi.mocked(documents.row).mockImplementation(async () => ({
    ...emptyRow,
    tags,
  }));
  vi.mocked(documents.setTagGroupValue)
    .mockRejectedValueOnce(new Error("Could not confirm the clear"))
    .mockImplementation(async (_id, _group, _previous, next) => {
      tags = next ? [next] : [];
      return tags;
    });
  const user = userEvent.setup();
  renderEditor(
    <StatusLineRegion>
      <DocumentEditor initial={doc} onClose={vi.fn()} />
    </StatusLineRegion>,
  );

  await user.click(await screen.findByRole("button", { name: "Edit tags" }));
  await screen.findByRole("option", { name: "spec" });
  await user.keyboard("{Escape}");
  const removeSpec = await screen.findByRole("button", {
    name: "Remove tag spec",
  });
  tags = ["note"];
  await user.click(removeSpec);

  await screen.findByText(/result couldn't be confirmed/i);
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  expect(
    screen.getByText(/review the current tags and choose again/i),
  ).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Remove tag spec" })).toBeNull();
  expect(documents.setTagGroupValue).toHaveBeenCalledExactlyOnceWith(
    "d1",
    "kind",
    "spec",
    null,
  );

  await user.click(screen.getByRole("button", { name: "Remove tag note" }));
  expect(documents.setTagGroupValue).toHaveBeenLastCalledWith(
    "d1",
    "kind",
    "note",
    null,
  );
  await user.click(await screen.findByRole("button", { name: "Undo" }));
  expect(documents.setTagGroupValue).toHaveBeenLastCalledWith(
    "d1",
    "kind",
    null,
    "note",
  );
});
