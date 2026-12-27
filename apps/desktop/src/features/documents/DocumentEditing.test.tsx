// @vitest-environment jsdom
import { EditorView } from "@codemirror/view";
import { invoke } from "@tauri-apps/api/core";
import {
  act,
  cleanup,
  createEvent,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeAll, expect, it, vi } from "vitest";
import { LazySourceEditor } from "@/features/markdown/MarkdownEditor";
import * as markdownOutline from "@/features/markdown/outline";
import type { DraftRetention } from "@/lib/api/attachments";
import { DraftRecoveryProvider } from "@/lib/draft-recovery";
import { DraftRecoveryGate } from "@/lib/draft-recovery-context";
import { TickingChanges } from "@/test/ticking-changes";
import { documents } from "./api";
import { DocumentEditor } from "./DocumentEditor";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/lib/sync-review-api", () => ({
  syncReview: { conflicts: vi.fn(async () => []) },
}));
vi.mock("./api", () => ({
  documents: {
    links: vi.fn().mockResolvedValue([[], []]),
    row: vi.fn().mockResolvedValue({
      id: "d1",
      heading: "",
      plans: [],
      tickets: [],
      tags: [],
    }),
    save: vi.fn(),
    version: vi.fn(),
  },
}));

beforeAll(() => {
  Range.prototype.getClientRects ??= () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect ??= () => new DOMRect();
  return LazySourceEditor.preload();
});
afterEach(() => {
  cleanup();
  Reflect.deleteProperty(HTMLElement.prototype, "isContentEditable");
  vi.restoreAllMocks();
});

function sourceWithHeadings(count: number) {
  return Array.from(
    { length: count },
    (_, index) =>
      `## Step ${index}\n\nMeasure **selected** items in the queue with a long title. Some background for the next change and a [link](https://example.org).\n\n- [x] One step done\n- [ ] Check this and that\n\n`,
  ).join("");
}

const savedReport = {
  id: "d1",
  title: "Report",
  body: "# Report\n\nSaved text.",
  created_at: "now",
  updated_at: "now",
  trashed: false,
};

function openDocument(body: string) {
  const initial = { ...savedReport, body };
  vi.mocked(documents.version).mockResolvedValue([initial.updated_at, false]);
  return render(
    <TickingChanges>
      <DocumentEditor initial={initial} onClose={vi.fn()} />
    </TickingChanges>,
  );
}

it.each([12, 55, 215])(
  "pauses the reader while inserting source text in a Document with %i headings",
  async (count) => {
    const body = sourceWithHeadings(count);
    const { container } = openDocument(body);
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    fireEvent.click(
      await screen.findByRole("button", { name: "Edit Markdown source" }),
    );
    const input = await screen.findByRole("textbox", {
      name: "Document source",
    });
    const editor = EditorView.findFromDOM(input)!;
    const scroller = container.querySelector(".document-main")!;
    const lookup = vi.spyOn(scroller, "querySelector");
    const parse = vi.spyOn(markdownOutline, "outlineOf");
    const estimate = screen.getByText(/^\d+ min read$/).textContent!;
    const added = `\nz ${"word ".repeat(459).trimEnd()}`;
    const headingLookups = () =>
      lookup.mock.calls.filter(([selector]) =>
        selector.startsWith('[id="step-'),
      ).length;

    fireEvent.keyDown(input, { key: "z", code: "KeyZ" });
    const keydown = headingLookups();
    act(() =>
      editor.dispatch({
        changes: { from: editor.state.doc.length, insert: added },
      }),
    );

    expect(editor.state.doc.toString()).toBe(body + added);
    expect({
      keydown,
      insertion: headingLookups() - keydown,
      parses: parse.mock.calls.length,
    }).toEqual({
      keydown: 0,
      insertion: 0,
      parses: 0,
    });
    const nextEstimate = `${Number.parseInt(estimate, 10) + 2} min read`;
    expect(screen.getByText(nextEstimate)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Done editing" }));
    expect(parse).toHaveBeenCalledExactlyOnceWith(body + added);
    expect(screen.getByText(nextEstimate)).toBeTruthy();
  },
);

it("keeps recovered rich edits protected and restores the full-width reader from the latest text", async () => {
  const saved = {
    title: savedReport.title,
    body: savedReport.body,
    suggestion: null,
  };
  const recoveredBody =
    "# Report\n\n## Step 0\n\nFirst.\n\n## Step 0\n\nSecond.\n\n## Step 1\n\nDraft text.";
  const retained = vi.fn();
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "draft_retentions") {
      return [
        {
          owner: "document:d1",
          kind: "draft",
          revision: 1,
          markdown: [recoveredBody],
          payload: {
            draft: { ...saved, body: recoveredBody },
            saved,
            id: savedReport.id,
            revision: savedReport.updated_at,
            pending: null,
            discarded: null,
            external: saved,
            externalRevision: "outside",
          },
        },
      ];
    }
    if (command === "draft_cutover_pending") return false;
    if (command === "retain_draft") {
      const { draft } = args as { draft: DraftRetention };
      retained(draft.markdown);
      return { ...draft, revision: draft.revision + 1 };
    }
  });
  const { container, unmount } = render(
    <DraftRecoveryProvider>
      <DraftRecoveryGate>
        <TickingChanges>
          <DocumentEditor
            initial={savedReport}
            onClose={vi.fn()}
            reading={{
              expanded: true,
              onExpandedChange: vi.fn(),
              place: null,
              previous: null,
              next: null,
              focus: null,
              onFocused: vi.fn(),
              onStep: vi.fn(),
            }}
          />
        </TickingChanges>
      </DraftRecoveryGate>
    </DraftRecoveryProvider>,
  );
  const input = await screen.findByRole("textbox", {
    name: "Document rich text",
  });
  const scroller = container.querySelector(".document-main")!;
  expect(scroller.hasAttribute("data-rail")).toBe(true);
  const lookup = vi.spyOn(scroller, "querySelector");
  const parse = vi.spyOn(markdownOutline, "outlineOf");

  // Slate needs an editable DOM selection, which jsdom does not provide by itself.
  Object.defineProperty(HTMLElement.prototype, "isContentEditable", {
    configurable: true,
    get(this: HTMLElement) {
      return this.closest('[contenteditable="true"]') !== null;
    },
  });
  input.focus();
  window
    .getSelection()
    ?.collapse(screen.getByText("Draft text.").firstChild!, 11);
  fireEvent(document, new Event("selectionchange"));
  fireEvent.keyDown(input, { key: "z", code: "KeyZ" });
  const paste = createEvent.paste(input);
  Object.defineProperty(paste, "clipboardData", {
    value: { getData: () => " Added." },
  });
  fireEvent(input, paste);
  const edited = recoveredBody.replace("Draft text.", "Draft text. Added.");
  await waitFor(() => expect(retained).toHaveBeenLastCalledWith([edited]));
  expect(parse).not.toHaveBeenCalled();
  expect(
    lookup.mock.calls.filter(([selector]) => selector.startsWith('[id="step-')),
  ).toEqual([]);
  expect(scroller.hasAttribute("data-rail")).toBe(true);

  fireEvent.click(screen.getByRole("button", { name: "Done editing" }));
  expect(parse).toHaveBeenCalledExactlyOnceWith(
    edited.slice("# Report\n\n".length),
  );
  expect(screen.getAllByRole("heading", { name: "Report" })).toHaveLength(1);
  expect(
    screen.getAllByRole("heading", { name: "Step 0" }).map(({ id }) => id),
  ).toEqual(["step-0", "step-0-1"]);
  expect(screen.getByText("Draft text. Added.")).toBeTruthy();
  expect(scroller.hasAttribute("data-rail")).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Edit" }));
  await screen.findByRole("textbox", { name: "Document rich text" });
  unmount();
  expect(retained).toHaveBeenLastCalledWith([edited]);
  expect(documents.save).not.toHaveBeenCalled();
});
