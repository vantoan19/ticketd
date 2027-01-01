// @vitest-environment jsdom
import { TestReads } from "@/lib/workspace-reads/testing";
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
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, expect, test, vi } from "vitest";
import { deferred } from "@/lib/workspace-reads/test-support";
import {
  ChatClientContext,
  ChatError,
  transcriptItemSchema,
  type Suggestion,
  type TranscriptItem,
} from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatsView } from "@/features/chats/ChatsView";
import { HarnessMark } from "@/features/chats/HarnessMark";
import {
  chatState,
  createMockChatClient,
  type MockChat,
} from "@/features/chats/mock-client";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
/** What each ResizeObserver watches, so a test can report a size change. */
const watching = new Map<Element, ResizeObserverCallback>();
window.ResizeObserver = class {
  constructor(private callback: ResizeObserverCallback) {}
  observe(element: Element) {
    watching.set(element, this.callback);
  }
  unobserve() {}
  disconnect() {}
};

// jsdom has no cascade or layout, so a rule that keeps a row to one line is read as text.
const css = readFileSync(join(__dirname, "chats.css"), "utf8").replace(
  /\/\*[\s\S]*?\*\//g,
  "",
);

afterEach(() => {
  vi.useRealTimers();
  cleanup();
  localStorage.clear();
  watching.clear();
});

test("a newly mounted harness mark can retry a failed catalog load", async () => {
  const client = createMockChatClient();
  client.harnessCatalog = vi
    .fn(client.harnessCatalog)
    .mockRejectedValueOnce(new Error("test catalog request failed"));
  const view = (second = false) => (
    <ChatClientContext value={client}>
      <HarnessMark harness="codex" name="Codex" />
      {second && <HarnessMark harness="claude-code" name="Claude Code" />}
    </ChatClientContext>
  );

  const { rerender } = render(view());
  await act(async () => {});
  const mark = screen.getByRole("img", { name: "Codex" });
  expect(mark.hasAttribute("data-dim")).toBe(true);
  expect(client.harnessCatalog).toHaveBeenCalledTimes(1);

  await act(async () => rerender(view(true)));
  expect(mark.hasAttribute("data-dim")).toBe(false);
  expect(client.harnessCatalog).toHaveBeenCalledTimes(2);
});

const at = "2026-11-10T10:00:00Z";
const ticket = (id: string, reference: string, status: string) => ({
  kind: "ticket" as const,
  id,
  reference,
  title: `${reference} title`,
  status,
});

async function show(
  chats: MockChat[],
  extra: Parameters<typeof createMockChatClient>[0] = {},
) {
  const client = createMockChatClient({ chats, ...extra });
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );
  const first = chats[0];
  if (first) {
    fireEvent.click(
      await screen.findByRole("button", {
        name: new RegExp(`^${first.chat.title}`),
      }),
    );
    await screen.findByRole("heading", { name: first.chat.title });
  }
  return client;
}

test("an attachment export failure pauses with its tab while another export finishes", async () => {
  const notes = { id: "notes", name: "notes.txt", media_type: "text/plain" };
  const summary = {
    id: "summary",
    name: "summary.txt",
    media_type: "text/plain",
  };
  const client = await show([
    {
      chat: chatState({ id: "c1", title: "Files sent" }),
      items: [
        {
          id: "u1",
          at,
          kind: "user",
          text: "Two files",
          delivery: "delivered",
          attachments: [notes, summary],
        },
      ],
    },
  ]);
  let failNotes!: (error: Error) => void;
  let finishSummary!: () => void;
  vi.spyOn(client, "exportAttachment")
    .mockImplementationOnce(
      () => new Promise<void>((_resolve, reject) => (failNotes = reject)),
    )
    .mockImplementationOnce(
      () => new Promise<void>((resolve) => (finishSummary = resolve)),
    );
  const list = within(screen.getByRole("list", { name: "Sent attachments" }));
  fireEvent.click(list.getByRole("button", { name: "notes.txt" }));
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  const notesTab = within(panel).getByRole("tab", {
    name: "notes.txt",
    selected: true,
  });
  expect(notesTab).toBeTruthy();
  const save = () => within(panel).getByRole("button", { name: "Export…" });
  fireEvent.click(save());
  // Keep notes.txt so opening summary.txt keeps both tabs concurrently.
  fireEvent.doubleClick(notesTab);
  fireEvent.click(list.getByRole("button", { name: "summary.txt" }));
  fireEvent.click(save());
  await act(async () => failNotes(new Error("Writing failed")));
  expect(save()).toHaveProperty("disabled", true);
  expect(within(panel).queryByRole("alert")).toBeNull();
  await act(async () => finishSummary());
  expect(save()).toHaveProperty("disabled", false);
  fireEvent.click(within(panel).getByRole("tab", { name: "notes.txt" }));
  expect(within(panel).getByRole("alert").textContent).toContain(
    "export “notes.txt”",
  );
  // Close the tab and re-open it to verify the failure state persists.
  fireEvent.click(
    within(panel).getByRole("button", { name: "Close notes.txt" }),
  );
  fireEvent.click(list.getByRole("button", { name: "notes.txt" }));
  const reopened = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  expect(within(reopened).getByRole("alert").textContent).toContain(
    "export “notes.txt”",
  );
});

test("sent HTML and text use passive previews once near the transcript viewport", async () => {
  const near = new Map<Element, IntersectionObserverCallback>();
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(private reveal: IntersectionObserverCallback) {}
      observe(element: Element) {
        near.set(element, this.reveal);
      }
      disconnect() {}
    },
  );
  const files = [
    { id: "report", name: "Launch report.html", media_type: "text/html" },
    { id: "notes", name: "Test notes.txt", media_type: "text/plain" },
    { id: "archive", name: "Screens.zip", media_type: "application/zip" },
  ];
  try {
    const client = await show([
      {
        chat: chatState({ id: "c1", title: "Launch results" }),
        items: [
          {
            id: "u1",
            at,
            kind: "user",
            text: "Files from the upload experiment",
            delivery: "delivered",
            attachments: files,
          },
        ],
      },
    ]);
    const read = vi
      .spyOn(client, "attachmentPreview")
      .mockResolvedValueOnce({
        kind: "html",
        text: '<h1>Upload completion</h1><script>document.body.remove()</script><img src="https://example.test/report.png"><a href="https://example.test">Read more</a>',
      })
      .mockResolvedValueOnce({
        kind: "text",
        text: " ".repeat(401) + "Two groups tested the upload flow.",
      });
    const list = screen.getByRole("list", { name: "Sent attachments" });
    const report = within(list).getByRole("button", {
      name: "Launch report.html",
      description: "HTML",
    });
    const notes = within(list).getByRole("button", {
      name: "Test notes.txt",
      description: "Text",
    });
    const fallback = within(list).getByRole("button", { name: "Screens.zip" });
    expect(report.querySelector("iframe")).toBeNull();
    expect(read).not.toHaveBeenCalled();
    act(() => {
      for (const [element, reveal] of near)
        if (list.contains(element))
          reveal(
            [{ isIntersecting: true }] as IntersectionObserverEntry[],
            {} as IntersectionObserver,
          );
    });

    expect(
      await within(notes).findByText("Two groups tested the upload flow."),
    ).toBeTruthy();
    expect(read.mock.calls).toEqual([
      ["c1", "report"],
      ["c1", "notes"],
    ]);
    const still = report.querySelector("iframe");
    expect(still?.getAttribute("sandbox")).toBe("");
    expect(still?.getAttribute("srcdoc")).toContain("Upload completion");
    expect(still?.getAttribute("srcdoc")).toContain("default-src 'none'");
    expect(still?.getAttribute("srcdoc")).not.toMatch(/<script|href=/);
    fireEvent.click(fallback);
    expect(
      await screen.findByRole("complementary", { name: "Tabs" }),
    ).toBeTruthy();
  } finally {
    vi.unstubAllGlobals();
  }
});

/** A turn still running, so its rows show unfolded. */
const steps = (
  ...list: Extract<TranscriptItem, { kind: "steps" }>["steps"]
): TranscriptItem[] => [
  {
    id: "u1",
    at,
    kind: "user",
    text: "Go",
    delivery: "delivered",
    turn_id: "t1",
  },
  {
    id: "turn:t1",
    at,
    kind: "turn",
    turn_id: "t1",
    started_at: at,
    outcome: "active",
  },
  { id: "s1", at, kind: "steps", steps: list, turn_id: "t1" },
];

test("the running Step keeps its spinner below earlier grouped Steps", async () => {
  await show([
    {
      chat: chatState({
        id: "live-step-icons",
        title: "Limiter",
        activity: "working",
      }),
      items: steps(
        { kind: "read", target: "a.ts", targets: [{ text: "a.ts" }] },
        {
          kind: "search",
          target: "x",
          targets: [{ text: "x" }],
          no_matches: true,
        },
        {
          kind: "run",
          target: "npm test",
          command: "npm test",
          state: "running",
        },
      ),
    },
  ]);
  const earlier = screen.getByRole("button", {
    name: "Explored 1 file · 1 search",
  });
  expect(earlier.getAttribute("aria-expanded")).toBe("false");
  const running = screen.getByRole("button", {
    name: "Running npm test",
  });
  const icon = (row: Element | undefined) =>
    row?.querySelector(".chat-row-icon svg")?.getAttribute("class");
  expect(icon(running)).toContain("lucide-loader-circle");

  fireEvent.click(earlier);
  const group = screen.getByRole("group", {
    name: "Explored 1 file · 1 search",
  });
  const rows = [...group.querySelectorAll(".chat-steps")];
  expect(icon(rows[0])).toContain("lucide-eye");
  expect(icon(rows[1])).toContain("lucide-search");
  expect(group.contains(running)).toBe(false);
  expect(
    group.compareDocumentPosition(running) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
});

const roles = readFileSync(
  join(__dirname, "../../components/ui/surface-roles/chats-chats.css"),
  "utf8",
).replace(/\/\*[\s\S]*?\*\//g, "");

test("only the step that runs is marked, and its verb and command take ink", async () => {
  await show([
    {
      chat: chatState({ id: "c1", title: "Limiter", activity: "working" }),
      items: steps(
        { kind: "read", target: "a.ts", targets: [{ text: "a.ts" }] },
        {
          kind: "run",
          target: "npm test",
          command: "npm test",
          state: "running",
        },
      ),
    },
  ]);
  await waitFor(() => {
    const rows = [...document.querySelectorAll(".chat-steps")];
    expect(rows.map((row) => row.hasAttribute("data-running"))).toEqual([
      false,
      true,
    ]);
  });
  // The cascade is read as text (jsdom has none); the spinner and clock stay muted.
  expect(roles).toMatch(
    /\.chat-steps\[data-running\] \.chat-step-verb,\s*\.chat-steps\[data-running\] \.chat-step-command \{[^}]*color: var\(--foreground\)/,
  );
});

test("the working line's spinner is in the step rows' icon box", async () => {
  await show([
    {
      chat: chatState({ id: "c1", title: "Limiter", activity: "working" }),
      items: steps({
        kind: "read",
        target: "a.ts",
        targets: [{ text: "a.ts" }],
      }),
    },
  ]);
  await waitFor(() =>
    expect(
      document.querySelector(".chat-working > .chat-row-icon > .ui-spin"),
    ).toBeTruthy(),
  );
});

test("a turn with a work line preserves its reading-column alignment", async () => {
  await show([
    {
      chat: chatState({ id: "c1", title: "Limiter" }),
      items: [
        ...steps(
          { kind: "read", target: "a.ts", targets: [{ text: "a.ts" }] },
          { kind: "run", target: "npm test", command: "npm test" },
        ),
        {
          id: "turn:t1",
          at,
          kind: "turn",
          turn_id: "t1",
          started_at: at,
          ended_at: at,
          outcome: "completed",
        },
        {
          id: "r1",
          at,
          kind: "response",
          state: "complete",
          text: "Done.",
          turn_id: "t1",
        },
      ],
    },
  ]);
  expect(
    document.querySelector(".chat-turnpart")?.hasAttribute("data-fold"),
  ).toBe(true);
  const partStyle = css.match(/\.chat-turnpart \{([^}]+)\}/)?.[1];
  expect(partStyle).toContain(
    "contain-intrinsic-block-size: auto var(--text-conversation-line)",
  );
  expect(partStyle).toContain("margin: -4px -12px;");
  expect(partStyle).toContain("padding: 4px 12px;");
  expect(partStyle).toContain(
    "margin-inline-end: calc(-1 * var(--chat-overhang));",
  );
  expect(partStyle).toContain("padding-inline-end: var(--chat-overhang);");
  expect(css).toMatch(/\.chat-turnpart\[data-fold\] \{\s*margin-block: -8px/);
});

test("a step row is one 20px line inside its 28px", () => {
  expect(css).toMatch(
    /\.chat-step-words\[data-line\] \{[^}]*height: 20px[^}]*white-space: nowrap/,
  );
});

test("a long work-line label stays on one line and ends in an ellipsis", () => {
  expect(css).toMatch(
    /\.chat-fold > span \{[^}]*overflow: hidden;\s*text-overflow: ellipsis;\s*white-space: nowrap/,
  );
});

test("the working spinner in a Chat status line never shrinks when detail text overflows", () => {
  expect(css).toMatch(
    /\.chat-status > \[data-slot="status-dot"\],\s*\.chat-status > :is\(svg, \.ui-spin\) \{[^}]*flex: none;/,
  );
});

test("a described command reads its description and opens to the exact command", async () => {
  await show([
    {
      chat: chatState({ id: "c1", title: "Limiter", activity: "working" }),
      items: steps(
        {
          kind: "run",
          target: "gh pr create --fill",
          command: "gh pr create --fill",
          description: "Create the PR with gh",
          output: "https://example.test/pull/1",
        },
        {
          kind: "run",
          target: "gh pr create --web",
          command: "gh pr create --web",
          description: "Open the PR in a browser",
          state: "failed",
          exit_code: 1,
        },
      ),
    },
  ]);
  const row = button("Create the PR with gh");
  expect(row.textContent).toBe("Create the PR with gh");
  expect(row.textContent).not.toContain("gh pr create");
  fireEvent.click(row);
  expect(
    screen.getByRole("region", { name: "Output of gh pr create --fill" })
      .textContent,
  ).toBe("$ gh pr create --fill\n\nhttps://example.test/pull/1");
  // A failed one keeps the description, then says it.
  expect(button("Open the PR in a browser, Failed").textContent).toBe(
    "Open the PR in a browser · Failed",
  );
});

test("a command with no description is one muted mono line", async () => {
  await show([
    {
      chat: chatState({ id: "c1", title: "Limiter", activity: "working" }),
      items: steps({
        kind: "run",
        target: "gh pr create --fill --title 'a long title'",
        command: "gh pr create --fill --title 'a long title'\n--body x",
        state: "failed",
      }),
    },
  ]);
  const row = screen.getByRole("button", { name: /^Run gh pr create/ });
  // Only the command's first line, set apart so a long one can end in an ellipsis.
  const command = row.querySelector(".chat-step-command");
  expect(command?.textContent).toBe(
    "gh pr create --fill --title 'a long title'",
  );
  expect(row.querySelector(".chat-step-words")?.hasAttribute("data-line")).toBe(
    true,
  );
  expect(row.textContent).toBe(
    "Run gh pr create --fill --title 'a long title' · Failed",
  );
});

test("a row naming two long files keeps to one line until its names cannot fit", async () => {
  await show([
    {
      chat: chatState({ id: "c1", title: "Limiter", activity: "working" }),
      items: steps({
        kind: "read",
        target: "host.rs",
        targets: [
          { text: "crates/ticketd-core/src/source/extension/host.rs" },
          { text: "docs/ticket-source-extensions-and-their-contracts.md" },
        ],
        state: "failed",
      }),
    },
  ]);
  const words = document.querySelector(".chat-step-words");
  // The cascade is read as text (jsdom has none): a line row names its files as
  // direct children, the dot and the outcome stay together, and nothing clips.
  expect(words?.hasAttribute("data-line")).toBe(true);
  expect(words?.querySelectorAll(":scope > .chat-file-name")).toHaveLength(2);
  expect(words?.lastElementChild?.className).toBe("chat-step-suffix");
  expect(words?.lastElementChild?.textContent).toMatch(/Failed$/);
  expect(css).toMatch(
    /\.chat-step-words\[data-line\] \{[^}]*flex-wrap: wrap[^}]*white-space: nowrap/,
  );
  // A name's flex basis is its minimum, so the row wraps only when the shrunken
  // names cannot fit, and otherwise they grow and truncate on the one line. The
  // row clips nothing, so a name's button and its focus ring stay visible
  // (measured in Chromium and WebKit at 340px and 480px; jsdom has no layout).
  expect(css).toMatch(
    /\.chat-step-words\[data-line\] \.chat-file-name \{[^}]*flex: 1 1 calc\(var\(--keep, 0\) \* 1ch \+ 4px\);[^}]*max-width: max-content/,
  );
  expect(css).not.toContain("chat-step-names");
  // A name gives way only down to "…" and its extension (--keep characters), so
  // the next word is never overlapped.
  expect(css).toMatch(/\.chat-file-name \{[^}]*min-width: calc\(var\(--keep/);
  const names = [
    ...(words?.querySelectorAll<HTMLElement>(".chat-file-name") ?? []),
  ];
  expect(names.map((name) => name.style.getPropertyValue("--keep"))).toEqual([
    "7", // host.rs is short: kept whole
    "4", // "…" and ".md"
  ]);
  expect(
    names.map((name) => name.querySelector(".chat-file-tail")?.textContent),
  ).toEqual(["host.rs", ".md"]);
});

test("a file in a step row shows its file name only while a folder keeps its path", async () => {
  await show([
    {
      chat: chatState({ id: "c1", title: "Limiter", activity: "working" }),
      items: steps(
        {
          kind: "edit",
          target: "src/auth/limiter.ts",
          targets: [{ text: "src/auth/limiter.ts" }],
          added_lines: 13,
          removed_lines: 0,
        },
        {
          kind: "read",
          variant: "list",
          target: "src/auth",
          targets: [{ text: "src/auth" }],
          output: "limiter.ts",
        },
      ),
    },
  ]);
  const file = button("Open src/auth/limiter.ts");
  expect(file.querySelector(".chat-path-dir")).toBeNull();
  expect(file.textContent).toBe("limiter.ts");
  // The row's count reads "+13" alone.
  expect(document.querySelector(".chat-file-counts")?.textContent).toBe("+13");
  // A folder in a row that opens keeps its muted folder prefix.
  const folder = document.querySelector(".chat-steps code.chat-path");
  expect(folder?.textContent).toBe("src/auth");
  expect(folder?.querySelector(".chat-path-dir")?.textContent).toBe("src/");
});

test("reads and searches in a row are one 'Explored' row that opens to what they named", async () => {
  await show([
    {
      chat: chatState({
        id: "explored-files",
        title: "Limiter",
        activity: "working",
      }),
      items: steps(
        { kind: "read", target: "a.ts", targets: [{ text: "src/a.ts" }] },
        {
          kind: "search",
          target: "limiter",
          targets: [{ text: "limiter", scope: "src" }],
        },
        {
          kind: "read",
          target: "b.ts",
          targets: [{ text: "src/b.ts" }, { text: "c.ts" }],
        },
      ),
    },
  ]);
  const row = await screen.findByRole("button", {
    name: "Explored 3 files · 1 search",
  });
  expect(row.textContent).toBe("Explored 3 files · 1 search");
  fireEvent.click(row);
  expect(button("Open src/a.ts")).toBeTruthy();
  expect(button("Open src/b.ts")).toBeTruthy();
  expect(button("Open c.ts")).toBeTruthy();
  expect(screen.getByText("limiter", { selector: "code" })).toBeTruthy();
});

test("a Read Step opens a working file tab with external open or a missing-file state", async () => {
  const user = userEvent.setup();
  const client = await show([
    {
      chat: chatState({
        id: "explored-gone-file",
        title: "Limiter",
        activity: "working",
      }),
      items: steps(
        {
          kind: "read",
          target: "src/auth/index.ts",
          targets: [
            { text: "src/auth/index.ts" },
            { text: "src/api/index.ts" },
          ],
        },
        { kind: "read", target: "old.ts", targets: [{ text: "old.ts" }] },
      ),
    },
  ]);
  const preview = vi
    .spyOn(client, "previewLocalFile")
    .mockImplementation(async (_chatId, path) => {
      if (path === "old.ts") throw new ChatError("gone", "File is missing.");
      return { kind: "text", text: "// Preview of index.ts" };
    });
  fireEvent.click(button("Read 3 files"));
  const first = button("Open src/auth/index.ts");
  // Main-agent steps show the file name only; the full path lives in the tooltip and accessible name.
  expect(first.textContent).toBe("index.ts");
  expect(first.querySelector(".chat-path-dir")).toBeNull();
  await user.click(first);
  const panel = await screen.findByRole("complementary", { name: "Tabs" });
  expect(
    within(panel).getByRole("tab", { name: "index.ts", selected: true }),
  ).toBeTruthy();
  expect(await within(panel).findByText("// Preview of index.ts")).toBeTruthy();
  expect(preview).toHaveBeenCalledWith(
    "explored-gone-file",
    "src/auth/index.ts",
  );
  expect(client.openedFiles).toEqual([]);
  await user.click(within(panel).getByRole("button", { name: "File actions" }));
  await user.click(
    await screen.findByRole("menuitem", { name: "Open externally" }),
  );
  expect(client.openedFiles).toEqual(["src/auth/index.ts"]);

  await user.click(button("Open old.ts"));
  expect(
    within(panel).getByRole("tab", { name: "old.ts", selected: true }),
  ).toBeTruthy();
  expect(
    await within(panel).findByText("File no longer available"),
  ).toBeTruthy();
  expect(preview).toHaveBeenCalledWith("explored-gone-file", "old.ts");
  const composer = document.querySelector<HTMLTextAreaElement>(
    ".chat-composer textarea",
  )!;
  await user.type(composer, "Also show the test.");
  const send = vi.spyOn(client, "send");
  await user.click(
    within(panel).getByRole("button", { name: "Ask for it again" }),
  );
  await waitFor(() =>
    expect(composer.value).toBe(
      "Also show the test.\n\nPlease share old.ts again.",
    ),
  );
  expect(document.activeElement).toBe(composer);
  expect(send).not.toHaveBeenCalled();
  await user.click(within(panel).getByRole("button", { name: "File actions" }));
  const external = await screen.findByRole("menuitem", {
    name: "Open externally",
  });
  expect(external.getAttribute("aria-disabled")).toBe("true");
  expect(client.openedFiles).toEqual(["src/auth/index.ts"]);
});

test("a bounded patch shows omitted paths and qualifies its line counts", async () => {
  const patch = {
    kind: "edit" as const,
    target: "src/a.ts",
    targets: [{ text: "src/a.ts" }],
    output: "Applied the patch.",
    omitted_files: { count: 2 },
    added_lines: 4,
    removed_lines: 1,
  };
  const items = steps(patch, {
    kind: "create",
    target: "src/exact.ts",
    targets: [{ text: "src/exact.ts" }],
    added_lines: 3,
    removed_lines: 0,
  }).map((item) => transcriptItemSchema.parse(item));
  const client = await show([
    {
      chat: chatState({ id: "c1", title: "Limiter", activity: "working" }),
      items,
    },
  ]);
  const row = button(
    "Edited 3 files (2 paths omitted), at least 4 lines added and 1 line removed",
  );
  expect(row.textContent).toContain("At least +4 −1");
  fireEvent.click(row);
  expect(button("Open src/a.ts")).toBeTruthy();
  expect(
    screen.getByText("Applied the patch.", { selector: "pre" }),
  ).toBeTruthy();
  expect(screen.getByText("+3")).toBeTruthy();
  const changes = vi.spyOn(client, "turnChanges").mockResolvedValue({
    commands: [],
    incomplete: true,
    files: [
      {
        path: "src/exact.ts",
        paths: ["src/exact.ts"],
        from: null,
        incomplete: false,
        diffs: [],
      },
      {
        path: "src/a.ts",
        paths: ["src/a.ts"],
        from: null,
        incomplete: false,
        diffs: [
          {
            path: "src/a.ts",
            binary: false,
            hunks: [
              {
                old_start: 1,
                old_count: 0,
                new_start: 1,
                new_count: 1,
                lines: [{ kind: "add", text: "recorded patch line" }],
              },
            ],
          },
        ],
      },
    ],
  });
  fireEvent.click(button("Open src/a.ts"));
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  expect(
    within(panel).getByRole("tab", { name: "Turn Changes", selected: true }),
  ).toBeTruthy();
  const target = await within(panel).findByRole("heading", {
    name: "src/a.ts",
  });
  await waitFor(() => expect(document.activeElement).toBe(target));
  expect(
    within(panel).getByText("+recorded patch line", { selector: "code" }),
  ).toBeTruthy();
  expect(
    within(panel).getByText("Some file paths were not recorded."),
  ).toBeTruthy();
  expect(changes).toHaveBeenCalledWith("c1", "s1", undefined);
  expect(client.openedFiles).toEqual([]);
});

test("an opened bounded patch shows its full failure output with the named paths", async () => {
  const retained = "Patch failed.";
  const full = `No matching context in src/b.ts.\n${retained}`;
  await show(
    [
      {
        chat: chatState({ id: "c1", title: "Limiter", activity: "working" }),
        items: steps({
          kind: "edit",
          target: "src/a.ts",
          targets: [{ text: "src/a.ts" }, { text: "src/b.ts" }],
          omitted_files: { count: 1 },
          state: "failed",
          output: retained,
          full_output: { tool_id: "patch", bytes: full.length },
        }),
      },
    ],
    { outputs: { patch: full } },
  );
  fireEvent.click(button("Edit 3 files (1 path omitted), Failed"));
  expect(screen.getByText(retained, { selector: "pre" })).toBeTruthy();
  expect(
    await screen.findByText(full, {
      selector: "pre",
      normalizer: (text) => text,
    }),
  ).toBeTruthy();
  expect(button("Open src/a.ts")).toBeTruthy();
  expect(button("Open src/b.ts")).toBeTruthy();
});

test.each([
  { folder: "~/code/web-app", detail: "Exit 1" },
  { folder: "/work/docs", detail: "Exit 1 · in /work/docs" },
])(
  "a command's detail strips terminal colour and reports $detail",
  async ({ folder, detail }) => {
    await show([
      {
        chat: chatState({ id: "c1", title: "Limiter", activity: "working" }),
        items: steps({
          kind: "run",
          target: "npm test",
          command: "npm test",
          state: "failed",
          exit_code: 1,
          folder,
          output: "\u001b[31mFAIL\u001b[0m limiter",
        }),
      },
    ]);
    fireEvent.click(button("Run npm test, Failed"));
    expect(
      screen.getByRole("region", { name: "Output of npm test" }).textContent,
    ).toBe("$ npm test\n\nFAIL limiter");
    expect(screen.getByText(detail)).toBeTruthy();
  },
);

test("an opened command shows its whole output; until then the view has only its end", async () => {
  await show(
    [
      {
        chat: chatState({ id: "c1", title: "Limiter", activity: "working" }),
        items: steps({
          kind: "run",
          target: "npm test",
          command: "npm test",
          output: "last line",
          full_output: { tool_id: "s1", bytes: 19 },
        }),
      },
    ],
    { outputs: { s1: "first line\nlast line" } },
  );
  fireEvent.click(button("Ran npm test"));
  const output = () =>
    screen.getByRole("region", { name: "Output of npm test" }).textContent;
  expect(output()).toBe("$ npm test\n\nlast line");
  await waitFor(() =>
    expect(output()).toBe("$ npm test\n\nfirst line\nlast line"),
  );
});

test("your message offers Copy and opens each of its images in a file tab", async () => {
  const image = (id: string) => ({
    id,
    display_name: `${id}.png`,
    original_filename: `${id}.png`,
    size_bytes: 10,
    kind: "local_snapshot" as const,
    locator: id,
  });
  await show([
    {
      chat: chatState({ id: "c1", title: "Limiter" }),
      items: [
        {
          id: "u1",
          at,
          kind: "user",
          text: "Both screens from staging.",
          delivery: "delivered",
          images: ["a", "b", "c", "d", "e"].map(image),
        },
      ],
    },
  ]);
  await screen.findByRole("button", { name: "Copy message" });
  for (const image of ["a", "b", "c", "d", "e"])
    expect(button(`Open image ${image}.png`)).toBeTruthy();
  fireEvent.click(button("Open image e.png"));
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  expect(
    within(panel).getByRole("tab", { name: "e.png", selected: true }),
  ).toBeTruthy();
  expect(within(panel).getByRole("tabpanel")).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();
});

const suggestions: Suggestion[] = [
  { kind: "continue", ticket: ticket("t14", "T-KQ14", "In progress"), at },
  { kind: "review", ticket: ticket("t12", "T-KQ12", "In review"), at },
  {
    kind: "triage",
    count: 3,
    links: [ticket("t7", "T-KQ7", "Todo"), ticket("t8", "T-KQ8", "Todo")],
    at,
  },
];

const button = (name: string) => screen.getByRole("button", { name });
const box = () =>
  screen.getByLabelText<HTMLTextAreaElement>(
    "Describe a task or ask a question",
  );

test("New Codex Chat offers slash commands before its first message", async () => {
  const client = await show([], {
    harnesses: [{ id: "codex", name: "Codex", status: "ready" }],
  });
  await screen.findByRole("button", { name: /Codex.*model/i });
  fireEvent.change(box(), { target: { value: "/mod" } });
  expect(await screen.findByRole("option", { name: /\/model/ })).toBeTruthy();
  fireEvent.keyDown(box(), { key: "Enter" });
  expect(
    await screen.findByRole("dialog", { name: "Harness and model" }),
  ).toBeTruthy();
  expect(box().value).toBe("");
  fireEvent.keyDown(screen.getByRole("dialog", { name: "Harness and model" }), {
    key: "Escape",
  });
  await screen.findByRole("button", { name: /^Permissions:/ });
  fireEvent.change(box(), { target: { value: "/perm" } });
  expect(
    await screen.findByRole("option", { name: /\/permissions/ }),
  ).toBeTruthy();
  fireEvent.keyDown(box(), { key: "Enter" });
  expect(await screen.findByRole("menu")).toBeTruthy();
  expect(await client.listChats("active")).toEqual([]);
});

test("New Codex Chat offers enabled skills and inserts a mention without sending", async () => {
  const client = await show([], {
    harnesses: [{ id: "codex", name: "Codex", status: "ready" }],
  });
  const skills = vi.fn(async () => [
    { name: "check-logs", description: "Inspect application logs" },
  ]);
  client.harnessSkills = skills;
  await screen.findByRole("button", { name: /Codex.*model/i });
  fireEvent.change(box(), { target: { value: "Use $" } });
  expect(
    await screen.findByRole("option", { name: /\$check-logs/ }),
  ).toBeTruthy();
  fireEvent.change(box(), { target: { value: "Use $ch" } });
  expect(
    await screen.findByRole("option", { name: /\$check-logs/ }),
  ).toBeTruthy();
  fireEvent.keyDown(box(), { key: "Tab" });
  expect(box().value).toBe("Use $check-logs ");
  expect(skills).toHaveBeenCalledWith("codex", null, undefined);
  expect(skills).toHaveBeenCalledTimes(1);
  expect(await client.listChats("active")).toEqual([]);
  fireEvent.keyDown(box(), { key: "Enter" });
  await waitFor(() => {
    expect(client.created[0]?.message).toBe("Use $check-logs");
  });
});

test("Tab selects a skill from the new Codex account after switching with the menu open", async () => {
  const work = { id: "5f812f5e-72d6-4dd4-b09a-7c255ed67411", name: "Work" };
  const client = createMockChatClient({
    harnesses: [{ id: "codex", name: "Codex", status: "ready" }],
  });
  vi.spyOn(client, "codexAccounts").mockResolvedValue([work]);
  vi.spyOn(client, "harnessSkills").mockImplementation(
    async (_harness, _folder, accountId) =>
      accountId === work.id
        ? [{ name: "work-skill", description: "Work account skill" }]
        : [
            { name: "system-skill", description: "System login skill" },
            { name: "system-extra", description: "Another System login skill" },
          ],
  );
  render(
    <ChatClientContext value={client}>
      <ChatProvider>
        <TestReads>
          <ChatsView />
        </TestReads>
      </ChatProvider>
    </ChatClientContext>,
  );

  fireEvent.change(box(), { target: { value: "$" } });
  const secondSkill = await screen.findByRole("option", {
    name: /\$system-extra/,
  });
  fireEvent.keyDown(box(), { key: "ArrowDown" });
  expect(secondSkill.getAttribute("aria-selected")).toBe("true");
  fireEvent.keyDown(button("Account: System login"), { key: "ArrowDown" });
  fireEvent.click(await screen.findByRole("menuitemradio", { name: "Work" }));

  await screen.findByRole("button", { name: "Account: Work" });
  expect(
    await screen.findByRole("option", { name: /\$work-skill/ }),
  ).toBeTruthy();
  expect(screen.queryByRole("option", { name: /\$system-/ })).toBeNull();
  fireEvent.keyDown(box(), { key: "Tab" });
  expect(box().value).toBe("$work-skill ");
});

test("a suggestion fills the box and links its record, never sends, and undoes as one step", async () => {
  const client = await show([], { suggestions });
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  const suggested = await screen.findByRole("region", { name: "Suggested" });
  expect(within(suggested).getAllByRole("button")).toHaveLength(3);
  fireEvent.click(within(suggested).getByRole("button", { name: /^Continue/ }));
  expect(box().value).toBe(
    "Continue T-KQ14 (T-KQ14 title). Read its latest update and linked Documents first, then pick up where it left off.",
  );
  expect(screen.getByRole("status").textContent).toBe("Linked T-KQ14.");
  expect(
    screen.getByText("T-KQ14 title", { selector: ".chat-chips *" }),
  ).toBeTruthy();
  // Hidden while the box holds text; nothing was sent.
  expect(screen.queryByRole("region", { name: "Suggested" })).toBeNull();
  expect(await client.listChats("active")).toEqual([]);
  fireEvent.keyDown(box(), { key: "z", metaKey: true });
  expect(box().value).toBe("");
  expect(
    screen.queryByText("T-KQ14 title", { selector: ".chat-chips *" }),
  ).toBeNull();
  expect(await screen.findByRole("region", { name: "Suggested" })).toBeTruthy();
});

test("New Chat shows the harness notice instead of the suggestions, never both", async () => {
  await show([], {
    suggestions,
    harnesses: [
      { id: "claude-code", name: "Claude Code", status: "not_signed_in" },
      { id: "codex", name: "Codex", status: "not_signed_in" },
    ],
  });
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  expect(await screen.findByText("Claude Code isn't signed in")).toBeTruthy();
  expect(screen.queryByRole("region", { name: "Suggested" })).toBeNull();
});

test("New Chat's folder button shows the folder's Project icon", async () => {
  const client = await show([]);
  client.folderProjects.set("/work/web-app", { id: "p1", title: "Web App" });
  client.nextFolder = "/work/web-app";
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  fireEvent.keyDown(screen.getByRole("button", { name: "Scratch folder" }), {
    key: "Enter",
  });
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Choose a folder…" }),
  );
  const folder = await screen.findByRole("button", {
    name: "Folder: /work/web-app",
  });
  await waitFor(() => expect(folder.textContent).toBe("WFolder: web-app"));
});

test("suggestions that fail to load say so and try again", async () => {
  const client = await show([], { suggestions });
  const real = client.suggestions;
  client.suggestions = () => Promise.reject(new Error("locked"));
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  expect(await screen.findByText(/Couldn't load suggestions\./)).toBeTruthy();
  client.suggestions = real;
  fireEvent.click(button("Try again"));
  expect(await screen.findByRole("region", { name: "Suggested" })).toBeTruthy();
});

test("suggestions wait 300 ms before reserving placeholders in one status region and clear immediately", async () => {
  const client = await show(
    [{ chat: chatState({ id: "c1", title: "Limiter" }), items: [] }],
    { suggestions },
  );
  const newChat = await screen.findByRole("button", { name: "New Chat" });

  vi.useFakeTimers();
  const pending = deferred<Suggestion[]>();
  client.suggestions = () => pending.promise;
  fireEvent.click(newChat);

  act(() => vi.advanceTimersByTime(299));
  expect(
    screen.queryByRole("status", { name: "Loading suggestions" }),
  ).toBeNull();
  expect(document.querySelector(".chat-suggestion-skel")).toBeNull();

  act(() => vi.advanceTimersByTime(1));
  const status = screen.getByRole("status", { name: "Loading suggestions" });
  expect(status.querySelectorAll(".chat-suggestion-skel")).toHaveLength(2);

  await act(async () => {
    pending.resolve(suggestions);
  });
  expect(
    screen.queryByRole("status", { name: "Loading suggestions" }),
  ).toBeNull();
  expect(screen.getByRole("region", { name: "Suggested" })).toBeTruthy();
});

test("New Chat Suggested rows omit relative timestamps and git folders show compact worktree-chip", async () => {
  const client = await show(
    [{ chat: chatState({ id: "c1", title: "Limiter" }), items: [] }],
    { suggestions },
  );
  client.projectCheckouts = [
    { project: { id: "p1", title: "Storefront" }, path: "/work/storefront" },
  ];
  vi.spyOn(client, "worktreeBranchChoices").mockResolvedValue({
    default_ref: "refs/heads/main",
    local_branches: ["main", "release"],
  });
  fireEvent.click(await screen.findByRole("button", { name: "New Chat" }));
  const suggested = await screen.findByRole("region", { name: "Suggested" });
  expect(suggested.querySelector(".chat-suggestion .chat-fine")).toBeNull();
  const rows = within(suggested).getAllByRole("button");
  expect(rows).toHaveLength(3);
  expect(rows[0]?.textContent).not.toContain("Nov");

  fireEvent.keyDown(
    screen.getByRole("button", { name: /^(Scratch folder|Folder: )/ }),
    { key: "Enter" },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", {
      name: "Storefront /work/storefront",
    }),
  );
  const checkbox = await screen.findByRole<HTMLInputElement>("checkbox", {
    name: "New worktree",
  });
  const chip = checkbox.closest(".worktree-chip");
  expect(chip).not.toBeNull();
  expect(chip?.textContent).toBe("Worktree · Off");

  fireEvent.click(checkbox);
  expect(checkbox.checked).toBe(true);
  expect(chip?.textContent).toMatch(/^Worktree · .+/);
  expect(chip?.textContent).not.toBe("Worktree · Off");
  expect(button("Worktree options: From main")).toBeTruthy();
});

test("a message that the pane later narrows to more than eight lines offers Show more", async () => {
  await show([
    {
      chat: chatState({ id: "c1", title: "Limiter" }),
      items: [
        {
          id: "u1",
          at,
          kind: "user",
          text: "Work on T-MP2: read README.md and say what it says.",
          delivery: "delivered",
        },
      ],
    },
  ]);
  expect(screen.queryByRole("button", { name: "Show more" })).toBeNull();
  const box = document.querySelector<HTMLElement>(".chat-you > div")!;
  Object.defineProperty(box, "clientHeight", {
    configurable: true,
    value: 160,
  });
  Object.defineProperty(box, "scrollHeight", {
    configurable: true,
    value: 240,
  });
  act(() => watching.get(box)?.([], {} as unknown as ResizeObserver));
  expect(screen.getByRole("button", { name: "Show more" })).toBeTruthy();
});

test("a one-line message whose mention pokes past its line offers no Show more", async () => {
  // CH-31: the mention chip overflows the 20px line by 2px.
  await show([
    {
      chat: chatState({ id: "c1", title: "Limiter" }),
      items: [
        {
          id: "u1",
          at,
          kind: "user",
          text: "Implement T-MP2.",
          delivery: "delivered",
        },
      ],
    },
  ]);
  const box = document.querySelector<HTMLElement>(".chat-you > div")!;
  box.style.lineHeight = "20px";
  Object.defineProperty(box, "clientHeight", { configurable: true, value: 20 });
  Object.defineProperty(box, "scrollHeight", {
    configurable: true,
    value: 22,
  });
  act(() => watching.get(box)?.([], {} as unknown as ResizeObserver));
  expect(screen.queryByRole("button", { name: "Show more" })).toBeNull();
});

test("groups 2+ image and PDF sent attachments into .rich-media-grid and opens Preview tab", async () => {
  await show([
    {
      chat: chatState({ id: "c1", title: "Sent Media" }),
      items: [
        {
          id: "u1",
          at,
          kind: "user",
          text: "Proof files attached.",
          delivery: "delivered",
          attachments: [
            {
              id: "s1",
              name: "before.png",
              media_type: "image/png",
            },
            {
              id: "s2",
              name: "audit.pdf",
              media_type: "application/pdf",
            },
          ],
        },
      ],
    },
  ]);

  const list = screen.getByRole("list", { name: "Sent attachments" });
  expect(list.className).toContain("rich-media-grid");
  expect(within(list).getByText("PNG")).toBeTruthy();
  expect(within(list).getByText("PDF")).toBeTruthy();

  fireEvent.click(button("Open audit.pdf"));
  const panel = await screen.findByRole("complementary", {
    name: "Tabs",
  });
  expect(
    within(panel).getByRole("tab", { name: "audit.pdf", selected: true }),
  ).toBeTruthy();
});

test("a message that was never sent is sent once from the queue, and Edit takes it out", async () => {
  const client = await show([
    {
      chat: chatState({
        id: "c1",
        title: "Limiter",
        queue: [{ id: "u1", text: "Which orders used a gift card?" }],
      }),
      items: [
        {
          id: "u1",
          at,
          kind: "user",
          text: "Which orders used a gift card?",
          delivery: "not_sent",
        },
      ],
    },
  ]);
  const sendNow = vi
    .spyOn(client, "sendQueuedNow")
    .mockReturnValue(new Promise<void>(() => {}));
  const edit = vi.spyOn(client, "editQueued");
  const send = vi.spyOn(client, "send");
  // A second press while the first is on its way sends nothing more.
  fireEvent.click(button("Send again"));
  fireEvent.click(button("Send again"));
  expect(sendNow.mock.calls).toEqual([["c1", "u1"]]);
  expect(send).not.toHaveBeenCalled();
  fireEvent.click(button("Edit"));
  await waitFor(() => expect(edit).toHaveBeenCalledWith("c1", "u1"));
});

test("a queued message names its files to the keyboard", async () => {
  await show([
    {
      chat: chatState({
        id: "c1",
        title: "Limiter",
        queue: [
          {
            id: "q1",
            text: "Check these",
            attachments: [
              { id: "a", name: "refund.pdf", media_type: "application/pdf" },
              { id: "b", name: "phone.png", media_type: "image/png" },
            ],
          },
        ],
      }),
    },
  ]);
  const row = screen.getByRole("group", { name: "Check these" });
  const files = document.getElementById(row.getAttribute("aria-describedby")!);
  expect(files?.textContent).toBe("2 files: refund.pdf, phone.png");
});
